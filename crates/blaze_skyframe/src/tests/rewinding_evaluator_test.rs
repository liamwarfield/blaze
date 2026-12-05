//! Ports of the `MemoizingEvaluatorTest` methods about `SkyFunction.Reset` and rewinding
//! (`resetSupported()`), run on the in-memory evaluator, which keeps edges
//! (`incrementalitySupported()`).

use super::*;
use crate::graph_inconsistency_receiver::{GraphInconsistencyReceiver, Inconsistency};
use crate::reset::Reset;
use crate::walkable_graph::WalkableGraph;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// A key of these tests; its value is a `String` (Java's `StringValue`).
#[derive(Clone, PartialEq, Eq, Hash)]
struct R(&'static str);

impl fmt::Debug for R {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl Key for R {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("REWIND_TEST");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
}

fn r(name: &'static str) -> SkyKey {
    SkyKey::new(R(name))
}

type RBuilder = Arc<dyn Fn(&mut Environment<'_>) -> ComputeResult + Send + Sync>;

/// The functions of the test keys (Java: `tester.getOrCreate(key).setBuilder(...)`).
#[derive(Default)]
struct Builders(Mutex<HashMap<&'static str, RBuilder>>);

impl Builders {
    fn set(
        &self,
        name: &'static str,
        f: impl Fn(&mut Environment<'_>) -> ComputeResult + Send + Sync + 'static,
    ) {
        self.0.lock().insert(name, Arc::new(f));
    }

    /// `setConstantValue(new StringValue(value))`.
    fn set_constant(&self, name: &'static str, value: &'static str) {
        self.set(name, move |_| {
            Ok(Some(Arc::new(value.to_string()) as SkyValue))
        });
    }
}

/// Java: `InconsistencyData`, recorded by `recordInconsistencies()`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct InconsistencyData {
    key: SkyKey,
    other_keys: Option<Vec<SkyKey>>,
    inconsistency: Inconsistency,
}

impl InconsistencyData {
    // Java: src/test/java/com/google/devtools/build/skyframe/MemoizingEvaluatorTest.java InconsistencyData.resetRequested
    fn reset_requested(key: SkyKey) -> InconsistencyData {
        InconsistencyData {
            key,
            other_keys: None,
            inconsistency: Inconsistency::ResetRequested,
        }
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/MemoizingEvaluatorTest.java InconsistencyData.rewind
    fn rewind(key: SkyKey, others: Vec<SkyKey>) -> InconsistencyData {
        InconsistencyData {
            key,
            other_keys: Some(others),
            inconsistency: Inconsistency::ParentForceRebuildOfChild,
        }
    }
}

#[derive(Default)]
struct RecordingReceiver(Mutex<Vec<InconsistencyData>>);

impl GraphInconsistencyReceiver for RecordingReceiver {
    fn note_inconsistency_and_maybe_throw(
        &self,
        key: &SkyKey,
        other_keys: Option<&[SkyKey]>,
        inconsistency: Inconsistency,
    ) {
        self.0.lock().push(InconsistencyData {
            key: key.clone(),
            other_keys: other_keys.map(|k| k.to_vec()),
            inconsistency,
        });
    }
}

fn evaluator(builders: Arc<Builders>, receiver: Arc<RecordingReceiver>) -> Evaluator {
    EvaluatorBuilder::new()
        .graph_inconsistency_receiver(receiver)
        .function(
            R::FUNCTION,
            move |key: &SkyKey, env: &mut Environment<'_>| {
                let name = key.downcast::<R>().expect("an R key").0;
                let f = builders.0.lock().get(name).cloned().expect("a builder");
                f(env)
            },
        )
        .build()
}

/// Java: `RewindableFunction`: `"stale"` on its first call, `"fresh"` afterwards.
#[derive(Default)]
struct RewindableFunction {
    calls: AtomicUsize,
}

const STALE_VALUE: &str = "stale";
const FRESH_VALUE: &str = "fresh";

impl RewindableFunction {
    fn compute(&self) -> ComputeResult {
        let calls = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        Ok(Some(
            Arc::new(if calls == 1 { STALE_VALUE } else { FRESH_VALUE }.to_string()) as SkyValue,
        ))
    }
}

fn string_of(value: &SkyValue) -> &str {
    value.downcast_ref::<String>().expect("a String value")
}

fn result_of(result: &EvaluationResult, key: &SkyKey) -> String {
    string_of(result.get_dyn(key).expect("a value")).to_owned()
}

fn sorted(mut keys: Vec<SkyKey>) -> Vec<String> {
    let mut names: Vec<String> = keys.drain(..).map(|k| format!("{k:?}")).collect();
    names.sort();
    names
}

fn rdeps(ev: &Evaluator, key: &SkyKey) -> Vec<String> {
    sorted(
        ev.get_reverse_deps(std::slice::from_ref(key))
            .into_iter()
            .flat_map(|(_, rdeps)| rdeps)
            .collect(),
    )
}

// Java: src/test/java/com/google/devtools/build/skyframe/MemoizingEvaluatorTest.java:2444 MemoizingEvaluatorTest.resetSelfOnly_singleDep_initialBuild
#[test]
fn reset_self_only_single_dep_initial_build() {
    let builders = Arc::new(Builders::default());
    let receiver = Arc::new(RecordingReceiver::default());
    let already_reset = Arc::new(AtomicBool::new(false));
    let top = r("top");
    let dep = r("dep");
    {
        let dep = dep.clone();
        let top = top.clone();
        builders.set("top", move |env| {
            if env.get_value_dyn(&dep)?.is_none() {
                return Ok(None);
            }
            if !already_reset.swap(true, Ordering::SeqCst) {
                return Ok(Some(Arc::new(Reset::self_only(top.clone())) as SkyValue));
            }
            Ok(Some(Arc::new("topVal".to_string()) as SkyValue))
        });
    }
    builders.set_constant("dep", "depVal");
    let ev = evaluator(builders, receiver.clone());

    let result = eval(&ev, false, 2, std::slice::from_ref(&top));

    assert_eq!(result_of(&result, &top), "topVal");
    assert_eq!(
        *receiver.0.lock(),
        vec![InconsistencyData::reset_requested(top.clone())]
    );
    assert_eq!(rdeps(&ev, &dep), vec!["top".to_string()]);
    assert_eq!(sorted(ev.get_direct_deps(&top)), vec!["dep".to_string()]);
}

// Java: src/test/java/com/google/devtools/build/skyframe/MemoizingEvaluatorTest.java:2664 MemoizingEvaluatorTest.resetSelfOnly_depNotRequestedAgainAfterReset
#[test]
fn reset_self_only_dep_not_requested_again_after_reset() {
    let builders = Arc::new(Builders::default());
    let receiver = Arc::new(RecordingReceiver::default());
    let already_reset = Arc::new(AtomicBool::new(false));
    let top = r("top");
    let flaky_dep = r("flakyDep");
    let stable_dep = r("stableDep");
    {
        let (top, flaky_dep, stable_dep) = (top.clone(), flaky_dep.clone(), stable_dep.clone());
        builders.set("top", move |env| {
            let reset = already_reset.load(Ordering::SeqCst);
            let keys = if reset {
                vec![stable_dep.clone()]
            } else {
                vec![stable_dep.clone(), flaky_dep.clone()]
            };
            env.get_values_and_exceptions(&keys)?;
            if env.values_missing() {
                return Ok(None);
            }
            if !reset {
                already_reset.store(true, Ordering::SeqCst);
                return Ok(Some(Arc::new(Reset::self_only(top.clone())) as SkyValue));
            }
            Ok(Some(Arc::new("topVal".to_string()) as SkyValue))
        });
    }
    builders.set_constant("stableDep", "stableDepVal");
    builders.set_constant("flakyDep", "flakyDepVal");
    let ev = evaluator(builders, receiver.clone());

    let result = eval(&ev, false, 2, std::slice::from_ref(&top));

    assert_eq!(result_of(&result, &top), "topVal");
    assert_eq!(
        *receiver.0.lock(),
        vec![InconsistencyData::reset_requested(top.clone())]
    );
    assert_eq!(
        sorted(ev.get_direct_deps(&top)),
        vec!["stableDep".to_string()]
    );
    assert_eq!(rdeps(&ev, &stable_dep), vec!["top".to_string()]);
    assert!(rdeps(&ev, &flaky_dep).is_empty());
}

// Java: src/test/java/com/google/devtools/build/skyframe/MemoizingEvaluatorTest.java:2768 MemoizingEvaluatorTest.rewindOneDep
#[test]
fn rewind_one_dep() {
    let builders = Arc::new(Builders::default());
    let receiver = Arc::new(RecordingReceiver::default());
    let rewindable_function = Arc::new(RewindableFunction::default());
    let top = r("top");
    let dep = r("dep");
    {
        let f = rewindable_function.clone();
        builders.set("dep", move |_| f.compute());
    }
    {
        let (top, dep) = (top.clone(), dep.clone());
        builders.set("top", move |env| {
            let Some(dep_value) = env.get_value_dyn(&dep)? else {
                return Ok(None);
            };
            if string_of(&dep_value) == STALE_VALUE {
                let mut rewind_graph = Reset::new_rewind_graph_for(top.clone());
                rewind_graph.put_edge(top.clone(), dep.clone());
                return Ok(Some(Arc::new(Reset::of(rewind_graph)) as SkyValue));
            }
            assert_eq!(string_of(&dep_value), FRESH_VALUE);
            Ok(Some(Arc::new("topVal".to_string()) as SkyValue))
        });
    }
    let ev = evaluator(builders, receiver.clone());

    let result = eval(&ev, false, 2, std::slice::from_ref(&top));

    assert_eq!(result_of(&result, &top), "topVal");
    let recorded = receiver.0.lock().clone();
    assert_eq!(recorded.len(), 2, "{recorded:?}");
    assert!(recorded.contains(&InconsistencyData::reset_requested(top.clone())));
    assert!(recorded.contains(&InconsistencyData::rewind(top.clone(), vec![dep.clone()])));
    assert_eq!(rewindable_function.calls.load(Ordering::SeqCst), 2);
    assert_eq!(rdeps(&ev, &dep), vec!["top".to_string()]);
    assert_eq!(sorted(ev.get_direct_deps(&top)), vec!["dep".to_string()]);
}

// Java: src/test/java/com/google/devtools/build/skyframe/MemoizingEvaluatorTest.java:3122 MemoizingEvaluatorTest.rewindTransitiveDep
#[test]
fn rewind_transitive_dep() {
    let builders = Arc::new(Builders::default());
    let receiver = Arc::new(RecordingReceiver::default());
    let rewindable_function = Arc::new(RewindableFunction::default());
    let top = r("top");
    let mid = r("mid");
    let bottom = r("bottom");
    {
        let f = rewindable_function.clone();
        builders.set("bottom", move |_| f.compute());
    }
    {
        // addDependency(bottom).setComputedValue(COPY).
        let bottom = bottom.clone();
        builders.set("mid", move |env| {
            Ok(env
                .get_value_dyn(&bottom)?
                .map(|v| Arc::new(string_of(&v).to_owned()) as SkyValue))
        });
    }
    {
        let (top, mid, bottom) = (top.clone(), mid.clone(), bottom.clone());
        builders.set("top", move |env| {
            let Some(mid_value) = env.get_value_dyn(&mid)? else {
                return Ok(None);
            };
            if string_of(&mid_value) == STALE_VALUE {
                let mut rewind_graph = Reset::new_rewind_graph_for(top.clone());
                rewind_graph.put_edge(top.clone(), mid.clone());
                rewind_graph.put_edge(mid.clone(), bottom.clone());
                return Ok(Some(Arc::new(Reset::of(rewind_graph)) as SkyValue));
            }
            assert_eq!(string_of(&mid_value), FRESH_VALUE);
            Ok(Some(Arc::new("topVal".to_string()) as SkyValue))
        });
    }
    let ev = evaluator(builders, receiver.clone());

    let result = eval(&ev, false, 2, std::slice::from_ref(&top));

    assert_eq!(result_of(&result, &top), "topVal");
    let recorded = receiver.0.lock().clone();
    assert_eq!(recorded.len(), 2, "{recorded:?}");
    assert!(recorded.contains(&InconsistencyData::reset_requested(top.clone())));
    // Postorder: bottom before mid.
    assert!(recorded.contains(&InconsistencyData::rewind(
        top.clone(),
        vec![bottom.clone(), mid.clone()]
    )));
    assert_eq!(rewindable_function.calls.load(Ordering::SeqCst), 2);
    assert_eq!(sorted(ev.get_direct_deps(&top)), vec!["mid".to_string()]);
    assert_eq!(rdeps(&ev, &mid), vec!["top".to_string()]);
    assert_eq!(sorted(ev.get_direct_deps(&mid)), vec!["bottom".to_string()]);
    assert_eq!(rdeps(&ev, &bottom), vec!["mid".to_string()]);
}

// ---------------------------------------------------------------------------------------------
// PORT: Blaze only (review EV-1, rewinding round 4). A function reads deps as done and the
// registration of its deps finds them dirty: another node rewound them in between (Java:
// `maybeHandleUndoneDepForDoneEntry`, BUILDING_PARENT_FOUND_UNDONE_CHILD). Java enqueues each dep
// that needs scheduling and waits for nothing; the blocking engine evaluates them in the
// registering thread, and no thread may wait on a dep it claimed but has not started.

/// How often each case runs, and how long one run may take before it counts as a hang.
const EV1_RUNS: usize = 30;
const EV1_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Runs `f` on its own thread; a run that does not end within [`EV1_TIMEOUT`] fails the test
/// (the hung threads are left behind; the test binary exits regardless).
fn with_timeout(what: String, f: impl FnOnce() + Send + 'static) {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)));
    });
    match rx.recv_timeout(EV1_TIMEOUT) {
        Ok(Ok(())) => {}
        Ok(Err(panic)) => std::panic::resume_unwind(panic),
        Err(_) => panic!("{what}: no result after {EV1_TIMEOUT:?} (hang)"),
    }
}

/// What a concurrent rewind does to each child (`dirtyRewindGraphAndResetEntry`): marks the done
/// node dirty with `DirtyType.REWIND`.
fn rewind_done_nodes(ev: &Evaluator, keys: &[SkyKey]) {
    use crate::node_entry::NodeEntry as _;
    for key in keys {
        let node = ev.graph.get_if_present(key).expect("a node");
        let mut state = node.lock();
        assert!(
            state
                .entry
                .mark_dirty(crate::node_entry::DirtyType::Rewind)
                .is_some(),
            "{key:?} was done"
        );
        state.refresh_snapshot();
    }
}

/// Blocks until `cond` holds (each check 1 ms apart), failing after [`EV1_TIMEOUT`].
fn await_condition(what: &str, cond: impl Fn() -> bool) {
    let start = std::time::Instant::now();
    while !cond() {
        assert!(start.elapsed() < EV1_TIMEOUT, "{what}: not reached");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// The evaluator of a case, reachable from the functions (which rewind nodes and watch their
/// state).
type EvSlot = Arc<std::sync::OnceLock<std::sync::Weak<Evaluator>>>;

fn ev_of(slot: &EvSlot) -> Arc<Evaluator> {
    slot.get()
        .and_then(std::sync::Weak::upgrade)
        .expect("the evaluator")
}

fn undone_child(parent: &SkyKey, child: &SkyKey) -> InconsistencyData {
    InconsistencyData {
        key: parent.clone(),
        other_keys: Some(vec![child.clone()]),
        inconsistency: Inconsistency::BuildingParentFoundUndoneChild,
    }
}

/// `top` reads `a` and `b` as done, and they are rewound before its deps are registered (once).
/// Returns the flag that tells the rewind is over.
fn set_top_rewinding_a_and_b(
    builders: &Builders,
    slot: &EvSlot,
    a: &SkyKey,
    b: &SkyKey,
) -> Arc<AtomicBool> {
    let (slot, a, b) = (slot.clone(), a.clone(), b.clone());
    let rewound = AtomicBool::new(false);
    let rewind_over = Arc::new(AtomicBool::new(false));
    let result = rewind_over.clone();
    builders.set("top", move |env| {
        let a_value = env.get_value_dyn(&a)?;
        let b_value = env.get_value_dyn(&b)?;
        let (Some(a_value), Some(b_value)) = (a_value, b_value) else {
            return Ok(None);
        };
        if !rewound.swap(true, Ordering::SeqCst) {
            rewind_done_nodes(&ev_of(&slot), &[a.clone(), b.clone()]);
            rewind_over.store(true, Ordering::SeqCst);
        }
        Ok(Some(
            Arc::new(format!("{}+{}", string_of(&a_value), string_of(&b_value))) as SkyValue,
        ))
    });
    result
}

/// Blocks until the registration of `top`'s deps has claimed `b` after its rewind (or someone
/// has evaluated it since).
fn await_b_claimed(slot: &EvSlot, b: &SkyKey, rewind_over: &AtomicBool) {
    let ev = ev_of(slot);
    let b_node = ev.graph.get_if_present(b).expect("b");
    await_condition("b claimed", || {
        let state = b_node.lock();
        rewind_over.load(Ordering::SeqCst) && (state.owner.is_some() || state.outcome.is_some())
    });
}

/// Self-wait: the registration finds two undone deps, `a` then `b`, and `a` depends on `b`. The
/// thread evaluating `a` needs `b`, which the same registration claimed and has not started.
#[test]
fn undone_deps_found_at_registration_first_depends_on_second() {
    for run in 0..EV1_RUNS {
        with_timeout(format!("self-wait run {run}"), || {
            let builders = Arc::new(Builders::default());
            let receiver = Arc::new(RecordingReceiver::default());
            let slot: EvSlot = Arc::default();
            let (top, a, b) = (r("top"), r("a"), r("b"));
            builders.set_constant("b", "bVal");
            {
                let b = b.clone();
                builders.set("a", move |env| {
                    Ok(env
                        .get_value_dyn(&b)?
                        .map(|v| Arc::new(format!("a({})", string_of(&v))) as SkyValue))
                });
            }
            set_top_rewinding_a_and_b(&builders, &slot, &a, &b);
            let ev = Arc::new(evaluator(builders, receiver.clone()));
            slot.set(Arc::downgrade(&ev)).expect("set once");

            assert_eq!(
                result_of(&eval(&ev, false, 2, std::slice::from_ref(&a)), &a),
                "a(bVal)"
            );
            let result = eval(&ev, false, 2, std::slice::from_ref(&top));

            assert_eq!(result_of(&result, &top), "a(bVal)+bVal");
            let recorded = receiver.0.lock().clone();
            assert!(recorded.contains(&undone_child(&top, &a)), "{recorded:?}");
            assert!(recorded.contains(&undone_child(&top, &b)), "{recorded:?}");
        });
    }
}

/// Cross-wait: the registration of `top`'s deps (thread 1) claims `a` and `b`; `c`, a root on
/// thread 2, needs `b` while thread 1 evaluates `a`, which needs `c`. Waiting on `b`'s unstarted
/// claim would block both threads.
#[test]
fn undone_dep_found_at_registration_needed_by_another_thread() {
    for run in 0..EV1_RUNS {
        with_timeout(format!("cross-wait run {run}"), || {
            let builders = Arc::new(Builders::default());
            let receiver = Arc::new(RecordingReceiver::default());
            let slot: EvSlot = Arc::default();
            let (top, a, b, c) = (r("top"), r("a"), r("b"), r("c"));
            let second_build = Arc::new(AtomicBool::new(false));
            let c_started = Arc::new(AtomicBool::new(false));
            builders.set_constant("b", "bVal");
            {
                let (c, second_build, c_started) =
                    (c.clone(), second_build.clone(), c_started.clone());
                builders.set("a", move |env| {
                    if !second_build.load(Ordering::SeqCst) {
                        return Ok(Some(Arc::new("aVal".to_string()) as SkyValue));
                    }
                    // `c` is being evaluated by the other thread.
                    await_condition("c started", || c_started.load(Ordering::SeqCst));
                    Ok(env
                        .get_value_dyn(&c)?
                        .map(|v| Arc::new(format!("a({})", string_of(&v))) as SkyValue))
                });
            }
            let rewind_over = set_top_rewinding_a_and_b(&builders, &slot, &a, &b);
            {
                let (slot, b, c_started) = (slot.clone(), b.clone(), c_started.clone());
                builders.set("c", move |env| {
                    c_started.store(true, Ordering::SeqCst);
                    await_b_claimed(&slot, &b, &rewind_over);
                    Ok(env
                        .get_value_dyn(&b)?
                        .map(|v| Arc::new(format!("c({})", string_of(&v))) as SkyValue))
                });
            }
            let ev = Arc::new(evaluator(builders, receiver.clone()));
            slot.set(Arc::downgrade(&ev)).expect("set once");

            let first = eval(&ev, false, 2, &[a.clone(), b.clone()]);
            assert_eq!(result_of(&first, &a), "aVal");
            second_build.store(true, Ordering::SeqCst);
            let result = eval(&ev, false, 2, &[top.clone(), c.clone()]);

            assert_eq!(result_of(&result, &c), "c(bVal)");
            assert_eq!(result_of(&result, &top), "a(c(bVal))+bVal");
            let recorded = receiver.0.lock().clone();
            assert!(recorded.contains(&undone_child(&top, &a)), "{recorded:?}");
            assert!(recorded.contains(&undone_child(&top, &b)), "{recorded:?}");
        });
    }
}

/// The original race (rewinding round 4, R4-B): another thread requests a dep that the
/// registration of a node's deps found needing scheduling, before the registering thread starts
/// it. The dep must have an owner then (Java: it is enqueued; the request waits for it), not
/// look in flight from an earlier evaluation.
#[test]
fn undone_dep_found_at_registration_requested_before_it_starts() {
    for run in 0..EV1_RUNS {
        with_timeout(format!("race run {run}"), || {
            let builders = Arc::new(Builders::default());
            let receiver = Arc::new(RecordingReceiver::default());
            let slot: EvSlot = Arc::default();
            let (top, a, b, c) = (r("top"), r("a"), r("b"), r("c"));
            builders.set_constant("a", "aVal");
            builders.set_constant("b", "bVal");
            let rewind_over = set_top_rewinding_a_and_b(&builders, &slot, &a, &b);
            {
                let (slot, b) = (slot.clone(), b.clone());
                builders.set("c", move |env| {
                    await_b_claimed(&slot, &b, &rewind_over);
                    Ok(env
                        .get_value_dyn(&b)?
                        .map(|v| Arc::new(format!("c({})", string_of(&v))) as SkyValue))
                });
            }
            let ev = Arc::new(evaluator(builders, receiver.clone()));
            slot.set(Arc::downgrade(&ev)).expect("set once");

            eval(&ev, false, 2, &[a.clone(), b.clone()]);
            let result = eval(&ev, false, 2, &[top.clone(), c.clone()]);

            assert_eq!(result_of(&result, &c), "c(bVal)");
            assert_eq!(result_of(&result, &top), "aVal+bVal");
        });
    }
}

/// Review EV-2 (round 5): another thread takes the claim of `b` that the registration of `top`'s
/// deps made, finishes `b`, and rewinds it again (a second consumer of the same lost output),
/// all while the registering thread is still evaluating `a`. When the registering thread reaches
/// `b`, `b` has no claim, no outcome and no owner: nothing evaluates it, and the thread must not
/// wait for it nor fail; `top` runs again and requests `b` anew.
#[test]
fn undone_dep_found_at_registration_finished_and_rewound_before_the_registering_thread_reaches_it()
{
    for run in 0..EV1_RUNS {
        with_timeout(format!("finished-and-rewound run {run}"), || {
            let builders = Arc::new(Builders::default());
            let receiver = Arc::new(RecordingReceiver::default());
            let slot: EvSlot = Arc::default();
            let (top, a, b, c) = (r("top"), r("a"), r("b"), r("c"));
            let second_build = Arc::new(AtomicBool::new(false));
            let b_rewound_again = Arc::new(AtomicBool::new(false));
            let top_calls = Arc::new(AtomicUsize::new(0));
            builders.set_constant("b", "bVal");
            {
                let (second_build, b_rewound_again) =
                    (second_build.clone(), b_rewound_again.clone());
                builders.set("a", move |_| {
                    if second_build.load(Ordering::SeqCst) {
                        // The registering thread stays in `a` until `b` was taken, finished and
                        // rewound again.
                        await_condition("b rewound again", || {
                            b_rewound_again.load(Ordering::SeqCst)
                        });
                    }
                    Ok(Some(Arc::new("aVal".to_string()) as SkyValue))
                });
            }
            let rewind_over = {
                // `top` as set_top_rewinding_a_and_b, counting its runs.
                let (slot, a, b, top_calls) =
                    (slot.clone(), a.clone(), b.clone(), top_calls.clone());
                let rewound = AtomicBool::new(false);
                let rewind_over = Arc::new(AtomicBool::new(false));
                let result = rewind_over.clone();
                builders.set("top", move |env| {
                    top_calls.fetch_add(1, Ordering::SeqCst);
                    let a_value = env.get_value_dyn(&a)?;
                    let b_value = env.get_value_dyn(&b)?;
                    let (Some(a_value), Some(b_value)) = (a_value, b_value) else {
                        return Ok(None);
                    };
                    if !rewound.swap(true, Ordering::SeqCst) {
                        rewind_done_nodes(&ev_of(&slot), &[a.clone(), b.clone()]);
                        rewind_over.store(true, Ordering::SeqCst);
                    }
                    Ok(Some(
                        Arc::new(format!("{}+{}", string_of(&a_value), string_of(&b_value)))
                            as SkyValue,
                    ))
                });
                result
            };
            {
                let (slot, b, b_rewound_again, top_calls) = (
                    slot.clone(),
                    b.clone(),
                    b_rewound_again.clone(),
                    top_calls.clone(),
                );
                let rewound_once = AtomicBool::new(false);
                builders.set("c", move |env| {
                    await_b_claimed(&slot, &b, &rewind_over);
                    // Takes `b`'s claim (the registering thread is in `a`) and finishes it.
                    let Some(b_value) = env.get_value_dyn(&b)? else {
                        return Ok(None);
                    };
                    if !rewound_once.swap(true, Ordering::SeqCst) {
                        // A second consumer of the same lost output rewinds `b` again.
                        rewind_done_nodes(&ev_of(&slot), std::slice::from_ref(&b));
                        b_rewound_again.store(true, Ordering::SeqCst);
                        // Nobody requests `b` until the registering thread has passed it: `top`
                        // runs again only after its registration loop.
                        await_condition("top restarted", || top_calls.load(Ordering::SeqCst) >= 2);
                    }
                    Ok(Some(
                        Arc::new(format!("c({})", string_of(&b_value))) as SkyValue
                    ))
                });
            }
            let ev = Arc::new(evaluator(builders, receiver.clone()));
            slot.set(Arc::downgrade(&ev)).expect("set once");

            eval(&ev, false, 2, &[a.clone(), b.clone()]);
            second_build.store(true, Ordering::SeqCst);
            let result = eval(&ev, false, 2, &[top.clone(), c.clone()]);

            assert_eq!(result_of(&result, &c), "c(bVal)");
            assert_eq!(result_of(&result, &top), "aVal+bVal");
            let recorded = receiver.0.lock().clone();
            assert!(recorded.contains(&undone_child(&top, &b)), "{recorded:?}");
        });
    }
}

/// Review EV-1 row (c) (round 5): a dep claimed by the registration of `top`'s deps depends on
/// `top`. The registering thread evaluates `b` on top of `top` in its stack; `b`'s request of
/// `top` closes a cycle, which the wait-for graph sees: `b` is in the cycle, nothing hangs and
/// nothing is evaluated twice.
#[test]
fn claimed_dep_that_depends_on_its_claimer_is_in_cycle() {
    for run in 0..EV1_RUNS {
        with_timeout(format!("claimed-dep cycle run {run}"), || {
            let builders = Arc::new(Builders::default());
            let receiver = Arc::new(RecordingReceiver::default());
            let slot: EvSlot = Arc::default();
            let (top, a, b) = (r("top"), r("a"), r("b"));
            let second_build = Arc::new(AtomicBool::new(false));
            let b_calls_in_second_build = Arc::new(AtomicUsize::new(0));
            builders.set_constant("a", "aVal");
            {
                let (top, second_build, b_calls) = (
                    top.clone(),
                    second_build.clone(),
                    b_calls_in_second_build.clone(),
                );
                builders.set("b", move |env| {
                    if !second_build.load(Ordering::SeqCst) {
                        return Ok(Some(Arc::new("bVal".to_string()) as SkyValue));
                    }
                    b_calls.fetch_add(1, Ordering::SeqCst);
                    Ok(env
                        .get_value_dyn(&top)?
                        .map(|v| Arc::new(format!("b({})", string_of(&v))) as SkyValue))
                });
            }
            set_top_rewinding_a_and_b(&builders, &slot, &a, &b);
            let ev = Arc::new(evaluator(builders, receiver.clone()));
            slot.set(Arc::downgrade(&ev)).expect("set once");

            eval(&ev, false, 2, &[a.clone(), b.clone()]);
            second_build.store(true, Ordering::SeqCst);
            let result = eval(&ev, false, 2, std::slice::from_ref(&top));

            let error = result
                .get_error(&top)
                .unwrap_or_else(|| panic!("top fails: {result:?}"));
            assert!(error.get_exception().is_none(), "{result:?}");
            let cycle_infos = error.get_cycle_info();
            assert!(!cycle_infos.is_empty(), "{result:?}");
            assert!(
                cycle_infos
                    .iter()
                    .any(|ci| ci.get_cycle().contains(&top) && ci.get_cycle().contains(&b)),
                "{cycle_infos:?}"
            );
            assert_eq!(b_calls_in_second_build.load(Ordering::SeqCst), 1);
        });
    }
}

/// Review EV-3 (round 6): a rewind of a node that is not done (`markDirty(REWIND)` is a no-op)
/// keeps that node's outcome of this evaluation. Root `x` reaches the cycle `a` <-> `b`, so `a`
/// ends this evaluation not done; meanwhile root `top` waits for that outcome and rewinds `a` (a
/// rewind graph may name any node), then runs again and requests `a`: it must find `a`'s outcome,
/// not a node "in flight from an earlier evaluation".
#[test]
fn rewinding_a_node_that_is_not_done_keeps_its_outcome() {
    for run in 0..EV1_RUNS {
        with_timeout(format!("rewind not-done run {run}"), || {
            let builders = Arc::new(Builders::default());
            let receiver = Arc::new(RecordingReceiver::default());
            let slot: EvSlot = Arc::default();
            let (top, x, a, b) = (r("top"), r("x"), r("a"), r("b"));
            let top_calls = Arc::new(AtomicUsize::new(0));
            for (name, dep) in [("x", a.clone()), ("a", b.clone()), ("b", a.clone())] {
                builders.set(name, move |env| {
                    Ok(env
                        .get_value_dyn(&dep)?
                        .map(|v| Arc::new(format!("({})", string_of(&v))) as SkyValue))
                });
            }
            {
                let (slot, top, a, top_calls) =
                    (slot.clone(), top.clone(), a.clone(), top_calls.clone());
                builders.set("top", move |env| {
                    if top_calls.fetch_add(1, Ordering::SeqCst) == 0 {
                        let ev = ev_of(&slot);
                        await_condition("a ended undone", || {
                            ev.graph.get_if_present(&a).is_some_and(|node| {
                                let state = node.lock();
                                state.snapshot().is_none() && state.outcome.is_some()
                            })
                        });
                        let mut rewind_graph = Reset::new_rewind_graph_for(top.clone());
                        rewind_graph.put_edge(top.clone(), a.clone());
                        return Ok(Some(Arc::new(Reset::of(rewind_graph)) as SkyValue));
                    }
                    Ok(env
                        .get_value_dyn(&a)?
                        .map(|v| Arc::new(format!("top({})", string_of(&v))) as SkyValue))
                });
            }
            let ev = Arc::new(evaluator(builders, receiver.clone()));
            slot.set(Arc::downgrade(&ev)).expect("set once");

            let result = eval(&ev, true, 2, &[x.clone(), top.clone()]);

            for key in [&x, &top] {
                let error = result
                    .get_error(key)
                    .unwrap_or_else(|| panic!("{key:?} fails: {result:?}"));
                assert!(
                    error
                        .get_cycle_info()
                        .iter()
                        .any(|ci| ci.get_cycle().contains(&a) && ci.get_cycle().contains(&b)),
                    "{result:?}"
                );
            }
            assert_eq!(top_calls.load(Ordering::SeqCst), 2);
            let recorded = receiver.0.lock().clone();
            assert!(
                recorded.contains(&InconsistencyData::rewind(top.clone(), vec![a.clone()])),
                "{recorded:?}"
            );
        });
    }
}

/// Review round 6, S3: a dep found undone at the registration of `top`'s deps (rewound since
/// `top` read it) ends `Aborted`: its re-evaluation requests `c`, which fails with
/// `--nokeep_going`. `top` ends the same way (`undone_dep`), the error is `c`'s, nothing hangs.
#[test]
fn undone_dep_found_at_registration_ends_aborted() {
    for run in 0..EV1_RUNS {
        with_timeout(format!("aborted run {run}"), || {
            let builders = Arc::new(Builders::default());
            let receiver = Arc::new(RecordingReceiver::default());
            let slot: EvSlot = Arc::default();
            let (top, a, b, c) = (r("top"), r("a"), r("b"), r("c"));
            let second_build = Arc::new(AtomicBool::new(false));
            builders.set_constant("b", "bVal");
            builders.set("c", |_| {
                Err(SkyFunctionException::persistent(SomeErrorException("c failed".into())).into())
            });
            {
                let (c, second_build) = (c.clone(), second_build.clone());
                builders.set("a", move |env| {
                    if !second_build.load(Ordering::SeqCst) {
                        return Ok(Some(Arc::new("aVal".to_string()) as SkyValue));
                    }
                    Ok(env
                        .get_value_dyn(&c)?
                        .map(|v| Arc::new(format!("a({})", string_of(&v))) as SkyValue))
                });
            }
            set_top_rewinding_a_and_b(&builders, &slot, &a, &b);
            let ev = Arc::new(evaluator(builders, receiver.clone()));
            slot.set(Arc::downgrade(&ev)).expect("set once");

            eval(&ev, false, 2, &[a.clone(), b.clone()]);
            second_build.store(true, Ordering::SeqCst);
            let result = eval(&ev, false, 2, std::slice::from_ref(&top));

            let error = result
                .get_error(&top)
                .unwrap_or_else(|| panic!("top fails: {result:?}"));
            let exception = error.get_exception().expect("c's exception");
            assert!(exception.to_string().contains("c failed"), "{result:?}");
            let recorded = receiver.0.lock().clone();
            assert!(recorded.contains(&undone_child(&top, &a)), "{recorded:?}");
        });
    }
}

/// Review round 6, S3: a dep found undone at the registration of `top`'s deps ends
/// `Interrupted`: its re-evaluation is interrupted. The evaluation reports the interrupt, nothing
/// hangs, and the next evaluation of `top` succeeds.
#[test]
fn undone_dep_found_at_registration_ends_interrupted() {
    for run in 0..EV1_RUNS {
        with_timeout(format!("interrupted run {run}"), || {
            let builders = Arc::new(Builders::default());
            let receiver = Arc::new(RecordingReceiver::default());
            let slot: EvSlot = Arc::default();
            let (top, a, b) = (r("top"), r("a"), r("b"));
            let second_build = Arc::new(AtomicBool::new(false));
            let interrupted_once = Arc::new(AtomicBool::new(false));
            builders.set_constant("b", "bVal");
            {
                let (slot, second_build, interrupted_once) =
                    (slot.clone(), second_build.clone(), interrupted_once.clone());
                builders.set("a", move |_| {
                    if second_build.load(Ordering::SeqCst)
                        && !interrupted_once.swap(true, Ordering::SeqCst)
                    {
                        ev_of(&slot).interrupt();
                        return Err(Interrupted.into());
                    }
                    Ok(Some(Arc::new("aVal".to_string()) as SkyValue))
                });
            }
            set_top_rewinding_a_and_b(&builders, &slot, &a, &b);
            let ev = Arc::new(evaluator(builders, receiver.clone()));
            slot.set(Arc::downgrade(&ev)).expect("set once");

            eval(&ev, false, 2, &[a.clone(), b.clone()]);
            second_build.store(true, Ordering::SeqCst);
            let interrupted = ev.evaluate(std::slice::from_ref(&top), &ctx(false, 2));
            assert!(matches!(interrupted, Err(Interrupted)), "{interrupted:?}");
            let recorded = receiver.0.lock().clone();
            assert!(recorded.contains(&undone_child(&top, &a)), "{recorded:?}");

            // Java: the caller consumes the interrupt status (`Thread.interrupted()`).
            ev.clear_interrupt();
            let result = eval(&ev, false, 2, std::slice::from_ref(&top));
            assert_eq!(result_of(&result, &top), "aVal+bVal");
        });
    }
}
