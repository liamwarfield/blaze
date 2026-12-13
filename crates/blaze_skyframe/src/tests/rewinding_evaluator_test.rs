//! Ports of the `MemoizingEvaluatorTest` methods about `SkyFunction.Reset` and rewinding
//! (`resetSupported()`), run on the in-memory evaluator, which keeps edges
//! (`incrementalitySupported()`).

use super::*;
use crate::graph_inconsistency_receiver::{GraphInconsistencyReceiver, Inconsistency};
use crate::graph_listener::{Context as ListenerContext, EventType, Order};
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

/// A non-hermetic key of these tests whose value is injected (Java's `nonHermeticKey` with
/// `tester.set(key, value)` and `tester.invalidate()`); its value is a `String`.
#[derive(Clone, PartialEq, Eq, Hash)]
struct NR(&'static str);

impl fmt::Debug for NR {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl Key for NR {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("REWIND_TEST_NONHERMETIC");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Nonhermetic;
    // Java's StringValue.equals.
    fn values_equal(old: &String, new: &String) -> bool {
        old == new
    }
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
        .function(NR::FUNCTION, {
            // An injected key is never computed; one with a builder is (Java's
            // `nonHermeticKey` with `setBuilder`).
            let builders = builders.clone();
            move |key: &SkyKey, env: &mut Environment<'_>| {
                let name = key.downcast::<NR>().expect("an NR key").0;
                let f = builders.0.lock().get(name).cloned().expect("a builder");
                f(env)
            }
        })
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

// Java: src/test/java/com/google/devtools/build/skyframe/MemoizingEvaluatorTest.java:2491 MemoizingEvaluatorTest.resetSelfOnly_singleDep_incrementalBuild
#[test]
fn reset_self_only_single_dep_incremental_build() {
    let builders = Arc::new(Builders::default());
    let receiver = Arc::new(RecordingReceiver::default());
    let already_reset = Arc::new(AtomicBool::new(false));
    let top = r("top");
    let dep = SkyKey::new(NR("dep"));
    {
        let dep = dep.clone();
        let top = top.clone();
        builders.set("top", move |env| {
            let Some(dep_value) = env.get_value_dyn(&dep)? else {
                return Ok(None);
            };
            let dep_value = dep_value.downcast_ref::<String>().expect("a String");
            if dep_value == "depVal2" && !already_reset.swap(true, Ordering::SeqCst) {
                return Ok(Some(Arc::new(Reset::self_only(top.clone())) as SkyValue));
            }
            Ok(Some(Arc::new("topVal".to_string()) as SkyValue))
        });
    }
    let ev = evaluator(builders, receiver.clone());
    ev.inject(NR("dep"), "depVal1".to_string());
    eval(&ev, false, 2, std::slice::from_ref(&top));
    assert!(receiver.0.lock().is_empty());

    ev.inject(NR("dep"), "depVal2".to_string());
    let result = eval(&ev, false, 2, std::slice::from_ref(&top));

    assert_eq!(result_of(&result, &top), "topVal");
    assert_eq!(
        *receiver.0.lock(),
        vec![InconsistencyData::reset_requested(top.clone())]
    );
    assert_eq!(rdeps(&ev, &dep), vec!["top".to_string()]);
    assert_eq!(sorted(ev.get_direct_deps(&top)), vec!["dep".to_string()]);
}

/// The function of `top` in the `resetSelfOnly_extraDepMissingAfterReset` cases: `dep`, then a
/// reset when `reset_now` says so (once), then `extraDep`.
fn top_with_extra_dep_after_reset(
    builders: &Builders,
    top: SkyKey,
    dep: SkyKey,
    extra_dep: SkyKey,
    reset_now: impl Fn(&str) -> bool + Send + Sync + 'static,
) {
    let already_reset = Arc::new(AtomicBool::new(false));
    builders.set("top", move |env| {
        let Some(dep_value) = env.get_value_dyn(&dep)? else {
            return Ok(None);
        };
        let dep_value = dep_value
            .downcast_ref::<String>()
            .expect("a String")
            .clone();
        if reset_now(&dep_value) && !already_reset.swap(true, Ordering::SeqCst) {
            return Ok(Some(Arc::new(Reset::self_only(top.clone())) as SkyValue));
        }
        if env.get_value_dyn(&extra_dep)?.is_none() {
            return Ok(None);
        }
        Ok(Some(Arc::new("topVal".to_string()) as SkyValue))
    });
}

fn names(keys: Vec<SkyKey>) -> Vec<String> {
    keys.iter().map(|k| format!("{k:?}")).collect()
}

// Java: src/test/java/com/google/devtools/build/skyframe/MemoizingEvaluatorTest.java:2547 MemoizingEvaluatorTest.resetSelfOnly_extraDepMissingAfterReset_initialBuild
#[test]
fn reset_self_only_extra_dep_missing_after_reset_initial_build() {
    let builders = Arc::new(Builders::default());
    let receiver = Arc::new(RecordingReceiver::default());
    let (top, dep, extra_dep) = (r("top"), r("dep"), r("extraDep"));
    top_with_extra_dep_after_reset(
        &builders,
        top.clone(),
        dep.clone(),
        extra_dep.clone(),
        |_| true,
    );
    builders.set_constant("dep", "depVal");
    builders.set_constant("extraDep", "extraDepVal");
    let ev = evaluator(builders, receiver.clone());

    let result = eval(&ev, false, 2, std::slice::from_ref(&top));

    assert_eq!(result_of(&result, &top), "topVal");
    assert_eq!(
        *receiver.0.lock(),
        vec![InconsistencyData::reset_requested(top.clone())]
    );
    assert_eq!(rdeps(&ev, &dep), vec!["top".to_string()]);
    assert_eq!(names(ev.get_direct_deps(&top)), vec!["dep", "extraDep"]);
    assert_eq!(rdeps(&ev, &extra_dep), vec!["top".to_string()]);
}

// Java: src/test/java/com/google/devtools/build/skyframe/MemoizingEvaluatorTest.java:2604 MemoizingEvaluatorTest.resetSelfOnly_extraDepMissingAfterReset_incrementalBuild
#[test]
fn reset_self_only_extra_dep_missing_after_reset_incremental_build() {
    let builders = Arc::new(Builders::default());
    let receiver = Arc::new(RecordingReceiver::default());
    let (top, dep, extra_dep) = (r("top"), SkyKey::new(NR("dep")), r("extraDep"));
    top_with_extra_dep_after_reset(
        &builders,
        top.clone(),
        dep.clone(),
        extra_dep.clone(),
        |v| v == "depVal2",
    );
    builders.set_constant("extraDep", "extraDepVal");
    let ev = evaluator(builders, receiver.clone());
    ev.inject(NR("dep"), "depVal1".to_string());
    eval(&ev, false, 2, std::slice::from_ref(&top));
    assert!(receiver.0.lock().is_empty());

    ev.inject(NR("dep"), "depVal2".to_string());
    let result = eval(&ev, false, 2, std::slice::from_ref(&top));

    assert_eq!(result_of(&result, &top), "topVal");
    assert_eq!(
        *receiver.0.lock(),
        vec![InconsistencyData::reset_requested(top.clone())]
    );
    assert_eq!(rdeps(&ev, &dep), vec!["top".to_string()]);
    assert_eq!(names(ev.get_direct_deps(&top)), vec!["dep", "extraDep"]);
    assert_eq!(rdeps(&ev, &extra_dep), vec!["top".to_string()]);
}

// Java: src/test/java/com/google/devtools/build/skyframe/MemoizingEvaluatorTest.java:2724 MemoizingEvaluatorTest.resetSelfOnly_evaluationAborted
#[test]
fn reset_self_only_evaluation_aborted() {
    let builders = Arc::new(Builders::default());
    let receiver = Arc::new(RecordingReceiver::default());
    let already_reset = Arc::new(AtomicBool::new(false));
    let top = r("top");
    let dep = r("dep");
    {
        let (top, dep) = (top.clone(), dep.clone());
        builders.set("top", move |env| {
            if already_reset.load(Ordering::SeqCst) {
                // Java: throw new InterruptedException("Evaluation aborted").
                return Err(Interrupted.into());
            }
            if env.get_value_dyn(&dep)?.is_none() {
                return Ok(None);
            }
            already_reset.store(true, Ordering::SeqCst);
            Ok(Some(Arc::new(Reset::self_only(top.clone())) as SkyValue))
        });
    }
    builders.set_constant("dep", "depVal");
    let ev = evaluator(builders, receiver.clone());

    assert_eq!(
        ev.evaluate(std::slice::from_ref(&top), &ctx(false, 2))
            .err(),
        Some(Interrupted)
    );
    assert_eq!(
        *receiver.0.lock(),
        vec![InconsistencyData::reset_requested(top.clone())]
    );
    receiver.0.lock().clear();

    let result = eval(&ev, false, 2, std::slice::from_ref(&dep));

    assert_eq!(result_of(&result, &dep), "depVal");
    assert!(receiver.0.lock().is_empty());
    // Java's getValues() holds every node, also one without a value.
    assert!(!ev.get_values_or_null().contains_key(&top));
    assert!(rdeps(&ev, &dep).is_empty());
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
        rewind_over.load(Ordering::SeqCst) && (state.owner().is_some() || state.has_outcome())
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
                                state.snapshot().is_none() && state.has_outcome()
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

// ---------------------------------------------------------------------------------------------
// Two parents rewind the same dep concurrently.

/// Java: `parentFunction` of the `twoParentsRewindSameDep` tests: reads `dep`; on its stale value,
/// meets the other parent at `parent_barrier` and rewinds `dep`; on its fresh value, runs
/// `on_fresh` and returns `"topVal"`.
fn set_rewinding_parent(
    builders: &Builders,
    name: &'static str,
    dep: &SkyKey,
    parent_barrier: &Arc<std::sync::Barrier>,
    on_fresh: Arc<dyn Fn() + Send + Sync>,
) {
    let (top, dep, parent_barrier) = (r(name), dep.clone(), parent_barrier.clone());
    builders.set(name, move |env| {
        let Some(dep_value) = env.get_value_dyn(&dep)? else {
            return Ok(None);
        };
        if string_of(&dep_value) == STALE_VALUE {
            parent_barrier.wait();
            let mut rewind_graph = Reset::new_rewind_graph_for(top.clone());
            rewind_graph.put_edge(top.clone(), dep.clone());
            return Ok(Some(Arc::new(Reset::of(rewind_graph)) as SkyValue));
        }
        assert_eq!(string_of(&dep_value), FRESH_VALUE);
        on_fresh();
        Ok(Some(Arc::new("topVal".to_string()) as SkyValue))
    });
}

/// The inconsistencies both `twoParentsRewindSameDep` parents record (Java's `containsExactly`,
/// in any order).
fn assert_two_parents_rewound(
    receiver: &RecordingReceiver,
    top1: &SkyKey,
    top2: &SkyKey,
    dep: &SkyKey,
) {
    let recorded = receiver.0.lock().clone();
    assert_eq!(recorded.len(), 4, "{recorded:?}");
    for top in [top1, top2] {
        assert!(
            recorded.contains(&InconsistencyData::reset_requested(top.clone())),
            "{recorded:?}"
        );
        assert!(
            recorded.contains(&InconsistencyData::rewind(top.clone(), vec![dep.clone()])),
            "{recorded:?}"
        );
    }
}

// Java: src/test/java/com/google/devtools/build/skyframe/MemoizingEvaluatorTest.java:2816 MemoizingEvaluatorTest.twoParentsRewindSameDep_markedDirtyOnce
#[test]
fn two_parents_rewind_same_dep_marked_dirty_once() {
    let builders = Arc::new(Builders::default());
    let receiver = Arc::new(RecordingReceiver::default());
    let rewindable_function = Arc::new(RewindableFunction::default());
    let parent_barrier = Arc::new(std::sync::Barrier::new(2));
    let (top1, top2, dep) = (r("top1"), r("top2"), r("dep"));
    {
        let f = rewindable_function.clone();
        builders.set("dep", move |_| f.compute());
    }
    set_rewinding_parent(&builders, "top1", &dep, &parent_barrier, Arc::new(|| {}));
    set_rewinding_parent(&builders, "top2", &dep, &parent_barrier, Arc::new(|| {}));
    let ev = evaluator(builders, receiver.clone());
    {
        let parent_barrier = parent_barrier.clone();
        ev.inject_graph_listener_for_testing(Arc::new(
            move |_key: &SkyKey,
                  event_type: EventType,
                  order: Order,
                  _context: &ListenerContext| {
                if event_type == EventType::MarkDirty && order == Order::After {
                    parent_barrier.wait();
                }
            },
        ));
    }

    let result = eval(&ev, false, 2, &[top1.clone(), top2.clone()]);

    assert_eq!(result_of(&result, &top1), "topVal");
    assert_eq!(result_of(&result, &top2), "topVal");
    assert_two_parents_rewound(&receiver, &top1, &top2, &dep);
    assert_eq!(rewindable_function.calls.load(Ordering::SeqCst), 2);
    assert_eq!(sorted(ev.get_direct_deps(&top1)), vec!["dep".to_string()]);
    assert_eq!(sorted(ev.get_direct_deps(&top2)), vec!["dep".to_string()]);
    assert_eq!(
        rdeps(&ev, &dep),
        vec!["top1".to_string(), "top2".to_string()]
    );
}

// Java: src/test/java/com/google/devtools/build/skyframe/MemoizingEvaluatorTest.java:2879 MemoizingEvaluatorTest.twoParentsRewindSameDep_markedDirtyTwice
#[test]
fn two_parents_rewind_same_dep_marked_dirty_twice() {
    let builders = Arc::new(Builders::default());
    let receiver = Arc::new(RecordingReceiver::default());
    let rewindable_function = Arc::new(RewindableFunction::default());
    let parent_barrier = Arc::new(std::sync::Barrier::new(2));
    let is_first_parent = Arc::new(AtomicBool::new(true));
    let first_parent_done = Latch::new(1);
    let (top1, top2, dep) = (r("top1"), r("top2"), r("dep"));
    {
        let f = rewindable_function.clone();
        builders.set("dep", move |_| f.compute());
    }
    for name in ["top1", "top2"] {
        let first_parent_done = first_parent_done.clone();
        set_rewinding_parent(
            &builders,
            name,
            &dep,
            &parent_barrier,
            Arc::new(move || first_parent_done.count_down()),
        );
    }
    let ev = evaluator(builders, receiver.clone());
    {
        let (is_first_parent, first_parent_done) =
            (is_first_parent.clone(), first_parent_done.clone());
        ev.inject_graph_listener_for_testing(Arc::new(
            move |_key: &SkyKey,
                  event_type: EventType,
                  order: Order,
                  _context: &ListenerContext| {
                if event_type == EventType::MarkDirty
                    && order == Order::Before
                    && !is_first_parent.swap(false, Ordering::SeqCst)
                {
                    // Lost the race. Wait for the first parent to finish so we rewind again. We
                    // could just wait for dep to finish, but then we might mark it dirty before
                    // the first parent uses it, which would lead to flaky
                    // BUILDING_PARENT_FOUND_UNDONE_CHILD inconsistencies.
                    first_parent_done.wait("the first parent did not finish");
                }
            },
        ));
    }

    let result = eval(&ev, false, 2, &[top1.clone(), top2.clone()]);

    assert_eq!(result_of(&result, &top1), "topVal");
    assert_eq!(result_of(&result, &top2), "topVal");
    assert_two_parents_rewound(&receiver, &top1, &top2, &dep);
    assert_eq!(rewindable_function.calls.load(Ordering::SeqCst), 3);
    assert_eq!(sorted(ev.get_direct_deps(&top1)), vec!["dep".to_string()]);
    assert_eq!(sorted(ev.get_direct_deps(&top2)), vec!["dep".to_string()]);
    assert_eq!(
        rdeps(&ev, &dep),
        vec!["top1".to_string(), "top2".to_string()]
    );
}

/// Java: the `rewindableErrorFunction` of the tests below: `"stale"` on its first call,
/// `GenericFunctionException(new SomeErrorException("error"))` afterwards.
fn rewindable_error_function() -> impl Fn(&mut Environment<'_>) -> ComputeResult + Send + Sync {
    let calls = AtomicUsize::new(0);
    move |_| {
        if calls.fetch_add(1, Ordering::SeqCst) == 0 {
            return Ok(Some(Arc::new(STALE_VALUE.to_string()) as SkyValue));
        }
        Err(SkyFunctionException::persistent(SomeErrorException("error".to_string())).into())
    }
}

/// Regression test for b/315301248.
///
/// In a `--nokeep_going` build, multiple parents attempt to rewind the same node concurrently. One
/// successfully dirties the node, which then completes with an error before the second parent
/// attempts to dirty the node again. If the second rewinding attempt actually transitions the node
/// from done (in error) to dirty, we would crash during error bubbling, which reasonably expects
/// the errorful node to be done. The solution is to ignore rewinding attempts on errorful nodes.
// Java: src/test/java/com/google/devtools/build/skyframe/MemoizingEvaluatorTest.java:2956 MemoizingEvaluatorTest.twoParentsRewindSameDep_depEvaluatesToErrorAfterRewind
#[test]
fn two_parents_rewind_same_dep_dep_evaluates_to_error_after_rewind() {
    let builders = Arc::new(Builders::default());
    let receiver = Arc::new(RecordingReceiver::default());
    let parent_barrier = Arc::new(std::sync::Barrier::new(2));
    let is_first_parent = Arc::new(AtomicBool::new(true));
    let dep_error_set = Latch::new(1);
    let (top1, top2, dep) = (r("top1"), r("top2"), r("dep"));
    builders.set("dep", rewindable_error_function());
    for name in ["top1", "top2"] {
        let (top, dep, parent_barrier) = (r(name), dep.clone(), parent_barrier.clone());
        builders.set(name, move |env| {
            let Some(dep_value) = env.get_value_dyn(&dep)? else {
                return Ok(None);
            };
            assert_eq!(string_of(&dep_value), STALE_VALUE);
            parent_barrier.wait();
            let mut rewind_graph = Reset::new_rewind_graph_for(top.clone());
            rewind_graph.put_edge(top.clone(), dep.clone());
            Ok(Some(Arc::new(Reset::of(rewind_graph)) as SkyValue))
        });
    }
    let ev = evaluator(builders, receiver.clone());
    {
        let (is_first_parent, dep_error_set, dep) =
            (is_first_parent.clone(), dep_error_set.clone(), dep.clone());
        ev.inject_graph_listener_for_testing(Arc::new(
            move |key: &SkyKey, event_type: EventType, order: Order, context: &ListenerContext| {
                if event_type == EventType::MarkDirty
                    && order == Order::Before
                    && !is_first_parent.swap(false, Ordering::SeqCst)
                {
                    // Lost the race. Wait for dep have its error set so that we attempt to rewind
                    // a done node in error.
                    dep_error_set.wait("dep's error was not set");
                } else if *key == dep
                    && event_type == EventType::SetValue
                    && order == Order::After
                    // `getMaybeErrorInfo(context) != null`: the context holds no value for an
                    // error.
                    && matches!(context, ListenerContext::Value(None))
                {
                    dep_error_set.count_down();
                }
            },
        ));
    }

    let result = eval(&ev, false, 2, &[top1.clone(), top2.clone()]);

    assert!(result.has_error());
    assert!(
        result
            .error_map()
            .iter()
            .any(|(k, _)| *k == top1 || *k == top2),
        "{:?}",
        result.error_map()
    );
    assert_two_parents_rewound(&receiver, &top1, &top2, &dep);

    let result = eval(&ev, false, 2, std::slice::from_ref(&dep));

    // The parents never completed, so an incremental build deletes them. Check that they are no
    // longer in the graph and that rdeps are removed from dep.
    assert_eq!(result.error_map().len(), 1, "{:?}", result.error_map());
    assert!(result.get_error(&dep).is_some());
    // Java's getValues() holds every node, also one without a value.
    let values = ev.get_values_or_null();
    assert!(!values.contains_key(&top1) && !values.contains_key(&top2));
    assert!(rdeps(&ev, &dep).is_empty(), "{:?}", rdeps(&ev, &dep));
}

/// Tests that when a node is rewound and evaluates to an error, its reverse transitive closure is
/// deleted from the graph, including parents that were done before rewinding took place.
// Java: src/test/java/com/google/devtools/build/skyframe/MemoizingEvaluatorTest.java:3041 MemoizingEvaluatorTest.depWithDoneParentEvaluatesToErrorAfterRewind_reverseTransitiveClosureDeleted
#[test]
fn dep_with_done_parent_evaluates_to_error_after_rewind_reverse_transitive_closure_deleted() {
    let builders = Arc::new(Builders::default());
    let receiver = Arc::new(RecordingReceiver::default());
    let good_top_done = Latch::new(1);
    let (good_top, bad_top) = (r("goodTop"), r("badTop"));
    let dep = SkyKey::new(NR("dep"));
    builders.set("dep", rewindable_error_function());
    {
        // addDependency(dep).setComputedValue(COPY).
        let dep = dep.clone();
        builders.set("goodTop", move |env| {
            Ok(env
                .get_value_dyn(&dep)?
                .map(|v| Arc::new(string_of(&v).to_owned()) as SkyValue))
        });
    }
    {
        let (bad_top, dep, good_top_done) = (bad_top.clone(), dep.clone(), good_top_done.clone());
        builders.set("badTop", move |env| {
            if env.get_value_dyn(&dep)?.is_none() {
                return Ok(None);
            }
            good_top_done.wait("goodTop was not done");
            let mut rewind_graph = Reset::new_rewind_graph_for(bad_top.clone());
            rewind_graph.put_edge(bad_top.clone(), dep.clone());
            Ok(Some(Arc::new(Reset::of(rewind_graph)) as SkyValue))
        });
    }
    let ev = evaluator(builders, receiver.clone());
    {
        let (good_top, good_top_done) = (good_top.clone(), good_top_done.clone());
        ev.inject_graph_listener_for_testing(Arc::new(
            move |key: &SkyKey, event_type: EventType, order: Order, _context: &ListenerContext| {
                if *key == good_top && event_type == EventType::SetValue && order == Order::After {
                    good_top_done.count_down();
                }
            },
        ));
    }

    let result = eval(&ev, false, 2, &[good_top.clone(), bad_top.clone()]);

    assert!(result.has_error());
    let error_keys: Vec<&SkyKey> = result.error_map().iter().map(|(k, _)| k).collect();
    assert_eq!(error_keys, vec![&bad_top]);
    assert_eq!(result_of(&result, &good_top), STALE_VALUE);
    let recorded = receiver.0.lock().clone();
    assert_eq!(recorded.len(), 2, "{recorded:?}");
    assert!(recorded.contains(&InconsistencyData::reset_requested(bad_top.clone())));
    assert!(recorded.contains(&InconsistencyData::rewind(
        bad_top.clone(),
        vec![dep.clone()]
    )));

    let result = eval(&ev, false, 2, &[]);

    assert!(!result.has_error());
    // Java's getValues() holds every node, also one without a value.
    let values = ev.get_values_or_null();
    for key in [&dep, &bad_top, &good_top] {
        assert!(!values.contains_key(key), "{key:?} is still in the graph");
    }
}

/// The `goodTop` (`addDependency(mid).setComputedValue(COPY)`) and `mid`-rewinding `badTop` of the
/// `evaluationAbortedWithRewoundNodeOnInvalidationPath` cases. `badTop` throws
/// `InterruptedException` on its re-run when `abort_on_rerun`.
fn set_good_and_bad_top(
    builders: &Builders,
    mid: &SkyKey,
    good_top_done: &Arc<Latch>,
    abort_on_rerun: bool,
    rewinding_in_progress: &Arc<AtomicBool>,
) {
    {
        let mid = mid.clone();
        builders.set("goodTop", move |env| {
            Ok(env
                .get_value_dyn(&mid)?
                .map(|v| Arc::new(string_of(&v).to_owned()) as SkyValue))
        });
    }
    let already_reset = AtomicBool::new(false);
    let (bad_top, mid, good_top_done, rewinding_in_progress) = (
        r("badTop"),
        mid.clone(),
        good_top_done.clone(),
        rewinding_in_progress.clone(),
    );
    builders.set("badTop", move |env| {
        if abort_on_rerun && already_reset.load(Ordering::SeqCst) {
            // Java: throw new InterruptedException("Evaluation aborted").
            return Err(Interrupted.into());
        }
        if env.get_value_dyn(&mid)?.is_none() {
            return Ok(None);
        }
        good_top_done.wait("goodTop was not done");
        already_reset.store(true, Ordering::SeqCst);
        rewinding_in_progress.store(true, Ordering::SeqCst);
        let mut rewind_graph = Reset::new_rewind_graph_for(bad_top.clone());
        rewind_graph.put_edge(bad_top.clone(), mid.clone());
        Ok(Some(Arc::new(Reset::of(rewind_graph)) as SkyValue))
    });
}

/// Counts `goodTop` down on its `SET_VALUE` after.
fn count_down_when_good_top_done(ev: &Evaluator, good_top: &SkyKey, good_top_done: &Arc<Latch>) {
    let (good_top, good_top_done) = (good_top.clone(), good_top_done.clone());
    ev.inject_graph_listener_for_testing(Arc::new(
        move |key: &SkyKey, event_type: EventType, order: Order, _context: &ListenerContext| {
            if *key == good_top && event_type == EventType::SetValue && order == Order::After {
                good_top_done.count_down();
            }
        },
    ));
}

/// The end of both `evaluationAbortedWithRewoundNodeOnInvalidationPath` cases: the aborted
/// evaluation's inconsistencies, then the incremental build after `bottom` changed.
fn assert_aborted_then_incremental_build(
    ev: &Evaluator,
    receiver: &RecordingReceiver,
    aborted: Result<EvaluationResult, Interrupted>,
    good_top: &SkyKey,
    mid: &SkyKey,
    bottom: &SkyKey,
    before_incremental_build: impl FnOnce(),
) {
    assert_eq!(aborted.err(), Some(Interrupted));
    let bad_top = r("badTop");
    let recorded = receiver.0.lock().clone();
    assert_eq!(recorded.len(), 2, "{recorded:?}");
    assert!(recorded.contains(&InconsistencyData::reset_requested(bad_top.clone())));
    assert!(recorded.contains(&InconsistencyData::rewind(bad_top, vec![mid.clone()])));

    before_incremental_build();
    ev.inject(NR("bottom"), "val2".to_string());
    let result = eval(ev, false, 2, std::slice::from_ref(good_top));

    assert_eq!(result_of(&result, good_top), "val2");
    assert_eq!(
        sorted(ev.get_direct_deps(good_top)),
        vec![format!("{mid:?}")]
    );
    assert_eq!(rdeps(ev, mid), vec![format!("{good_top:?}")]);
    assert_eq!(sorted(ev.get_direct_deps(mid)), vec![format!("{bottom:?}")]);
    assert_eq!(rdeps(ev, bottom), vec![format!("{mid:?}")]);
}

/// Bottom-up invalidation relies on the invariant that a dirty node's rdeps are dirty or in the
/// invalidation frontier. Here a value propagates from `bottom` to `mid` to `goodTop`; after
/// `goodTop` is done, `badTop` rewinds `mid`, and the evaluation is aborted. On the incremental
/// build `bottom` changes, and the only path from `bottom` to `goodTop` goes through `mid`, which
/// is dirty. The solution: rewound nodes are treated like inflight nodes and deleted (with their
/// reverse transitive closure) before the next evaluation.
// Java: src/test/java/com/google/devtools/build/skyframe/MemoizingEvaluatorTest.java:3194 MemoizingEvaluatorTest.evaluationAbortedWithRewoundNodeOnInvalidationPath_dirty
#[test]
fn evaluation_aborted_with_rewound_node_on_invalidation_path_dirty() {
    let builders = Arc::new(Builders::default());
    let receiver = Arc::new(RecordingReceiver::default());
    let good_top_done = Latch::new(1);
    let rewinding_in_progress = Arc::new(AtomicBool::new(false));
    let (good_top, bad_top, mid) = (r("goodTop"), r("badTop"), r("mid"));
    let bottom = SkyKey::new(NR("bottom"));
    set_good_and_bad_top(
        &builders,
        &mid,
        &good_top_done,
        true,
        &rewinding_in_progress,
    );
    {
        // addDependency(bottom).setComputedValue(COPY).
        let bottom = bottom.clone();
        builders.set("mid", move |env| {
            Ok(env
                .get_value_dyn(&bottom)?
                .map(|v| Arc::new(string_of(&v).to_owned()) as SkyValue))
        });
    }
    let ev = evaluator(builders, receiver.clone());
    count_down_when_good_top_done(&ev, &good_top, &good_top_done);
    // setConstantValue(new StringValue("val1")) of a non-hermetic key, later `tester.set`.
    ev.inject(NR("bottom"), "val1".to_string());

    let aborted = ev.evaluate(&[good_top.clone(), bad_top], &ctx(false, 2));

    assert_aborted_then_incremental_build(&ev, &receiver, aborted, &good_top, &mid, &bottom, || {});
}

/// Like [`evaluation_aborted_with_rewound_node_on_invalidation_path_dirty`], except that the
/// rewound node is inflight when the evaluation is aborted, so this works without the special
/// handling of rewound nodes.
// Java: src/test/java/com/google/devtools/build/skyframe/MemoizingEvaluatorTest.java:3262 MemoizingEvaluatorTest.evaluationAbortedWithRewoundNodeOnInvalidationPath_inflight
#[test]
fn evaluation_aborted_with_rewound_node_on_invalidation_path_inflight() {
    let builders = Arc::new(Builders::default());
    let receiver = Arc::new(RecordingReceiver::default());
    let good_top_done = Latch::new(1);
    let rewinding_in_progress = Arc::new(AtomicBool::new(false));
    let (good_top, bad_top) = (r("goodTop"), r("badTop"));
    let mid = SkyKey::new(NR("mid"));
    let bottom = SkyKey::new(NR("bottom"));
    set_good_and_bad_top(
        &builders,
        &mid,
        &good_top_done,
        false,
        &rewinding_in_progress,
    );
    {
        let (bottom, rewinding_in_progress) = (bottom.clone(), rewinding_in_progress.clone());
        builders.set("mid", move |env| {
            if rewinding_in_progress.load(Ordering::SeqCst) {
                // Java: throw new InterruptedException("Evaluation aborted").
                return Err(Interrupted.into());
            }
            // Java: return env.getValue(bottom).
            Ok(env
                .get_value_dyn(&bottom)?
                .map(|v| Arc::new(string_of(&v).to_owned()) as SkyValue))
        });
    }
    let ev = evaluator(builders, receiver.clone());
    count_down_when_good_top_done(&ev, &good_top, &good_top_done);
    ev.inject(NR("bottom"), "val1".to_string());

    let aborted = ev.evaluate(&[good_top.clone(), bad_top], &ctx(false, 2));

    assert_aborted_then_incremental_build(
        &ev,
        &receiver,
        aborted,
        &good_top,
        &mid,
        &bottom,
        || rewinding_in_progress.store(false, Ordering::SeqCst),
    );
}

// Review O-1 of docs/reviews/2026-12-12-performance-engine.md. Thread A commits "k" and, before
// it publishes, "p"'s Reset rewinds "k" and "p"'s thread C claims it again. A's publication must
// not hand A's value to the threads that wait for the new evaluation, and the wait graph must
// keep naming C as the thread that computes "k". Java has no publication: the parents are
// signalled with a version only and read the entry again, where the rewind left it not done
// (IncrementalInMemoryNodeEntry.java:139 setValue, :287 markDirty, both under the entry's lock).
//
// - "w" requests "k" and computes it on A (first value "k1"); A stops before its publication
//   until C has started computing "k" again.
// - "x" waits for "k" while A computes it.
// - "p" reads "k1" once A has committed it and resets, rewinding "k"; its second run claims "k"
//   on C, which computes "k2" once A has published.
// - "y" requests "k" after A's publication, while C computes it: strictly after the rewind.
#[test]
fn rewound_and_reclaimed_between_commit_and_publish() {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};
    fn wait_until(flag: &AtomicBool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !flag.load(Ordering::SeqCst) {
            assert!(Instant::now() < deadline, "timed out");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let builders = Arc::new(Builders::default());
        let receiver = Arc::new(RecordingReceiver::default());
        let k = r("k");
        let calls = Arc::new(AtomicUsize::new(0));
        let x_requesting = Arc::new(AtomicBool::new(false));
        let committed = Arc::new(AtomicBool::new(false));
        let rebuild_started = Arc::new(AtomicBool::new(false));
        let published = Arc::new(AtomicBool::new(false));
        let rebuilder: Arc<Mutex<Option<std::thread::ThreadId>>> = Arc::default();
        let owner_after_publish: Arc<Mutex<Option<Option<std::thread::ThreadId>>>> = Arc::default();
        {
            let (calls, x_requesting, rebuild_started, published, rebuilder) = (
                calls.clone(),
                x_requesting.clone(),
                rebuild_started.clone(),
                published.clone(),
                rebuilder.clone(),
            );
            builders.set("k", move |_| {
                let call = calls.fetch_add(1, Ordering::SeqCst) + 1;
                if call == 1 {
                    // Let "x" reach its wait.
                    wait_until(&x_requesting);
                    std::thread::sleep(Duration::from_millis(300));
                } else {
                    *rebuilder.lock() = Some(std::thread::current().id());
                    rebuild_started.store(true, Ordering::SeqCst);
                    wait_until(&published);
                    // Let "y" reach its request.
                    std::thread::sleep(Duration::from_millis(300));
                }
                Ok(Some(Arc::new(format!("k{call}")) as SkyValue))
            });
        }
        for (name, flag) in [("w", None), ("x", Some(x_requesting.clone()))] {
            let k = k.clone();
            builders.set(name, move |env| {
                if let Some(flag) = &flag {
                    flag.store(true, Ordering::SeqCst);
                }
                let Some(v) = env.get_value_dyn(&k)? else {
                    return Ok(None);
                };
                Ok(Some(
                    Arc::new(format!("{name}:{}", string_of(&v))) as SkyValue
                ))
            });
        }
        {
            let (k, committed) = (k.clone(), committed.clone());
            builders.set("p", move |env| {
                wait_until(&committed);
                let Some(v) = env.get_value_dyn(&k)? else {
                    return Ok(None);
                };
                if string_of(&v) == "k1" {
                    let p = r("p");
                    let mut rewind_graph = Reset::new_rewind_graph_for(p.clone());
                    rewind_graph.put_edge(p, k.clone());
                    return Ok(Some(Arc::new(Reset::of(rewind_graph)) as SkyValue));
                }
                Ok(Some(Arc::new(format!("p:{}", string_of(&v))) as SkyValue))
            });
        }
        {
            let (k, published) = (k.clone(), published.clone());
            builders.set("y", move |env| {
                wait_until(&published);
                let Some(v) = env.get_value_dyn(&k)? else {
                    return Ok(None);
                };
                Ok(Some(Arc::new(format!("y:{}", string_of(&v))) as SkyValue))
            });
        }
        let ev = evaluator(builders, receiver);
        {
            let (k, committed, rebuild_started) =
                (k.clone(), committed.clone(), rebuild_started.clone());
            let first = Arc::new(AtomicBool::new(true));
            *ev.before_publish_for_testing.lock() = Some(Arc::new(move |_ev, key| {
                if *key == k && first.swap(false, Ordering::SeqCst) {
                    committed.store(true, Ordering::SeqCst);
                    wait_until(&rebuild_started);
                }
            }));
        }
        {
            let (k, published, owner_after_publish) =
                (k.clone(), published.clone(), owner_after_publish.clone());
            *ev.after_publish_for_testing.lock() = Some(Arc::new(move |ev, key| {
                if *key == k && !published.load(Ordering::SeqCst) {
                    *owner_after_publish.lock() = Some(ev.key_owner_for_testing(key));
                    published.store(true, Ordering::SeqCst);
                }
            }));
        }
        let roots = [r("w"), r("x"), r("p"), r("y")];
        let result = eval(&ev, true, 4, &roots);
        let values: Vec<String> = roots.iter().map(|key| result_of(&result, key)).collect();
        let rebuilder = rebuilder.lock().expect("k computed twice");
        let owner = owner_after_publish.lock().expect("A published");
        tx.send((values, rebuilder, owner, calls.load(Ordering::SeqCst)))
            .unwrap();
    });
    let (values, rebuilder, owner_after_publish, calls) = rx
        .recv_timeout(Duration::from_secs(60))
        .expect("the evaluation did not finish");
    assert_eq!(calls, 2);
    // A returns its own value to its requester: Java signalled "w" with the commit.
    assert_eq!(values[0], "w:k1");
    // Neither the waiter woken after the rewind nor the request made after it reads A's value.
    assert_eq!(values[1], "x:k2");
    assert_eq!(values[2], "p:k2");
    assert_eq!(values[3], "y:k2");
    assert_eq!(owner_after_publish, Some(rebuilder));
}
