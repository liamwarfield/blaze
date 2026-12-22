//! Port of `EagerInvalidatorTest`, run as Java's two suites: `DeletingInvalidatorTest` (tests
//! named `<name>_deleting`) and `DirtyingInvalidatorTest` (`<name>_dirtying`).
//!
//! PORT: Java evaluates with a `ParallelEvaluator` made on the test's graph; here an evaluator
//! (whose graph the invalidators are run on) evaluates.

use super::invalidation_progress_receiver::{
    InvalidationProgressReceiver, InvalidationProgressReceiverAdapter, InvalidationState,
};
use super::*;
use crate::invalidation::{DeletingInvalidationState, EagerInvalidator, InvalidationType};
use crate::node_entry::NodeEntry;
use crate::progress::DirtyAndInflightTrackingProgressReceiver;
use blaze_util::concurrent::count_down_latch::CountDownLatch;
use blaze_util::thread_interrupt::{self, InterruptedException, ThreadInterrupt};

/// The suite: Java's `DeletingInvalidatorTest` or `DirtyingInvalidatorTest`.
#[derive(Clone, Copy, PartialEq)]
enum Suite {
    Deleting,
    Dirtying,
}

/// Java: the test's `state` field (`newInvalidationState()`).
enum State {
    Deleting(DeletingInvalidationState),
    Dirtying(crate::invalidation::InvalidationState),
}

/// Java: `EagerInvalidatorTest`'s fields: the graph (here the evaluator's), the tester and the
/// invalidation state.
struct Fixture {
    suite: Suite,
    tester: Arc<Tester>,
    ev: Evaluator,
    state: Mutex<State>,
    /// Java: the test's `visitor` field (`AtomicReference<InvalidatingNodeVisitor<?>>`), of which
    /// the tests read only the interruption latch.
    visitor_interruption_latch: VisitorLatch,
    /// Java: `TrackingAwaiter.INSTANCE`'s recorded exceptions (asserted empty by the
    /// interrupt tests, as Java's `@After` does).
    awaiter_errors: Arc<Mutex<Vec<String>>>,
}

type VisitorLatch = Arc<Mutex<Option<Arc<CountDownLatch>>>>;

/// `visitor.get().getInterruptionLatchForTestingOnly()`.
fn interruption_latch(visitor: &VisitorLatch) -> Arc<CountDownLatch> {
    visitor
        .lock()
        .clone()
        .expect("NullPointerException: no visitor ran")
}

/// Java: `TrackingAwaiter.awaitLatchAndTrackExceptions(latch, errorMessage)`.
// Java: src/test/java/com/google/devtools/build/skyframe/TrackingAwaiter.java:72 TrackingAwaiter.awaitLatchAndTrackExceptions
// Java: src/test/java/com/google/devtools/build/skyframe/TrackingAwaiter.java:55 TrackingAwaiter.waitAndMaybeThrowInterrupt
fn await_latch_and_track_exceptions(
    errors: &Mutex<Vec<String>>,
    latch: &CountDownLatch,
    error_message: &str,
) {
    if latch.await_uninterruptibly(WAIT_TIMEOUT) {
        // Latch was released. We can ignore the interrupt state.
        return;
    }
    let e = if thread_interrupt::interrupted() {
        "InterruptedException".to_string()
    } else {
        format!("AssertionError: {error_message}")
    };
    errors.lock().push(format!("{error_message}: {e}"));
    panic!("{e}");
}

impl Fixture {
    fn new(suite: Suite) -> Self {
        let tester = new_tester();
        let ev = tester_evaluator(tester.clone());
        Fixture::with_evaluator(suite, tester, ev)
    }

    /// The fixture on an evaluator of the test's own (a test that sets its graph:
    /// `graph = new InMemoryGraphImpl()` with functions the tester cannot give).
    fn with_evaluator(suite: Suite, tester: Arc<Tester>, ev: Evaluator) -> Self {
        Fixture {
            suite,
            tester,
            ev,
            state: Mutex::new(match suite {
                // Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:645 DeletingInvalidatorTest.newInvalidationState
                Suite::Deleting => State::Deleting(DeletingInvalidationState::new()),
                // Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:787 DirtyingInvalidatorTest.newInvalidationState
                Suite::Dirtying => {
                    State::Dirtying(crate::invalidation::InvalidationState::dirtying())
                }
            }),
            visitor_interruption_latch: Arc::new(Mutex::new(None)),
            awaiter_errors: Arc::new(Mutex::new(Vec::new())),
        }
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/TrackingAwaiter.java:90 TrackingAwaiter.assertNoErrors
    fn assert_no_awaiter_errors(&self) {
        let errors = std::mem::take(&mut *self.awaiter_errors.lock());
        assert!(errors.is_empty(), "{errors:?}");
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:76 EagerInvalidatorTest.expectedState
    fn expected_state(&self) -> InvalidationState {
        match self.suite {
            Suite::Deleting => InvalidationState::Deleted,
            Suite::Dirtying => InvalidationState::Dirty,
        }
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:89 EagerInvalidatorTest.gcExpected
    fn gc_expected(&self) -> bool {
        self.suite == Suite::Deleting
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:128 EagerInvalidatorTest.reverseDepsPresent
    fn reverse_deps_present(&self) -> bool {
        self.suite == Suite::Dirtying
    }

    /// `invalidate(graph, progressReceiver, keys)` of the suite.
    // Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:616 DeletingInvalidatorTest.invalidate
    // Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:763 DirtyingInvalidatorTest.invalidate
    fn invalidate(
        &self,
        progress_receiver: &Arc<DirtyAndInflightTrackingProgressReceiver>,
        keys: &[SkyKey],
    ) -> Result<(), InterruptedException> {
        let diff: Vec<SkyKey> = keys.to_vec();
        match &mut *self.state.lock() {
            State::Deleting(state) => {
                let wrapper =
                    DirtyAndInflightTrackingProgressReceiver::new(progress_receiver.clone());
                if let Some(mut v) = EagerInvalidator::create_deleting_visitor_if_needed(
                    &self.ev.graph,
                    diff,
                    &wrapper,
                    state,
                    true,
                ) {
                    *self.visitor_interruption_latch.lock() =
                        Some(v.get_interruption_latch_for_testing_only());
                    v.run()?;
                }
            }
            State::Dirtying(state) => {
                if let Some(mut v) = EagerInvalidator::create_invalidating_visitor_if_needed(
                    &self.ev.graph,
                    diff,
                    progress_receiver,
                    state,
                ) {
                    *self.visitor_interruption_latch.lock() =
                        Some(v.get_interruption_latch_for_testing_only());
                    v.run()?;
                }
            }
        }
        Ok(())
    }

    fn state_is_empty(&self) -> bool {
        match &*self.state.lock() {
            State::Deleting(s) => s.is_empty(),
            State::Dirtying(s) => s.is_empty(),
        }
    }

    /// `state.getInvalidationsForTesting()`.
    fn invalidations_for_testing(&self) -> HashSet<(SkyKey, InvalidationType)> {
        match &*self.state.lock() {
            State::Deleting(s) => s.get_invalidations_for_testing(),
            State::Dirtying(s) => s.get_invalidations_for_testing(),
        }
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:134 DeletingInvalidatorTest.defaultInvalidationType
    // Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:793 DirtyingInvalidatorTest.defaultInvalidationType
    fn default_invalidation_type(&self) -> InvalidationType {
        match self.suite {
            Suite::Deleting => InvalidationType::Deleted,
            Suite::Dirtying => InvalidationType::Changed,
        }
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:101 EagerInvalidatorTest.assertChanged
    fn assert_changed(&self, key: &SkyKey) {
        let entry = self.ev.graph.get_if_present(key);
        if self.gc_expected() {
            assert!(entry.is_none());
        } else {
            assert!(entry.unwrap().lock().entry.is_changed());
        }
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:110 EagerInvalidatorTest.assertDirtyAndNotChanged
    fn assert_dirty_and_not_changed(&self, key: &SkyKey) {
        let entry = self.ev.graph.get_if_present(key);
        if self.gc_expected() {
            assert!(entry.is_none());
        } else {
            let entry = entry.unwrap();
            let state = entry.lock();
            assert!(state.entry.is_dirty());
            assert!(!state.entry.is_changed());
        }
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:440 EagerInvalidatorTest.constructLargeGraph
    fn construct_large_graph(&self, size: usize) -> Vec<SkyKey> {
        let mut random = JavaRandom::new(random_seed());
        let mut values = Vec::with_capacity(size);
        for i in 0..size {
            let i_string = leak(i.to_string());
            let i_key = nk(i_string);
            self.tester.set_key(i_key.clone(), i_string);
            self.tester.set(i_string, i_string);
            for j in 0..i {
                if random.next_int(3) == 0 {
                    self.tester
                        .add_dependency_key(i_key.clone(), nk(leak(j.to_string())));
                }
            }
            values.push(i_key);
        }
        values
    }

    /// Returns a subset of `nodes` that are still valid and so can be invalidated.
    // Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:459 EagerInvalidatorTest.getValuesToInvalidate
    fn get_values_to_invalidate(&self, nodes: &[SkyKey]) -> HashSet<(SkyKey, InvalidationType)> {
        let mut result = HashSet::new();
        let mut random = JavaRandom::new(random_seed());
        for node in nodes {
            if !self.is_invalidated(node) && (result.is_empty() || random.next_int(3) == 0) {
                // Add at least one node, if we can.
                result.insert((node.clone(), self.default_invalidation_type()));
            }
        }
        result
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:167 EagerInvalidatorTest.invalidateWithoutError
    fn invalidate_without_error(
        &self,
        progress_receiver: &Arc<DirtyAndInflightTrackingProgressReceiver>,
        keys: &[SkyKey],
    ) -> Result<(), InterruptedException> {
        self.invalidate(progress_receiver, keys)?;
        assert!(self.state_is_empty());
        Ok(())
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:92 EagerInvalidatorTest.isInvalidated
    fn is_invalidated(&self, key: &SkyKey) -> bool {
        let entry = self.ev.graph.get_if_present(key);
        if self.gc_expected() {
            entry.is_none()
        } else {
            entry.is_none_or(|e| e.lock().entry.is_dirty())
        }
    }

    fn eval(&self, keep_going: bool, keys: &[SkyKey]) -> EvaluationResult {
        eval(&self.ev, keep_going, 4, keys)
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:180 EagerInvalidatorTest.assertValueValue
    fn assert_value_value(&self, name: &'static str, expected_value: &str) {
        let r = self.eval(false, &[k(name)]);
        assert_eq!(*r.get(&T(name)).unwrap(), expected_value);
    }

    fn reverse_deps_for_done_entry(&self, key: &SkyKey) -> HashSet<SkyKey> {
        self.ev
            .graph
            .get_if_present(key)
            .unwrap()
            .lock()
            .entry
            .get_reverse_deps_for_done_entry()
            .into_iter()
            .collect()
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:599 EagerInvalidatorTest.setupInvalidatableGraph
    fn setup_invalidatable_graph(&self) {
        let a_key = nk("a");
        self.tester.set_key(a_key.clone(), "a");
        self.tester.set("b", "b");
        self.tester
            .add_dependency_key(k("ab"), a_key.clone())
            .add_dependency("ab", "b");
        self.assert_value_value("ab", "ab");
        self.tester.set_key(a_key, "c");
    }
}

fn null_receiver() -> Arc<DirtyAndInflightTrackingProgressReceiver> {
    Arc::new(DirtyAndInflightTrackingProgressReceiver::new(Arc::new(
        crate::progress::NULL,
    )))
}

/// An `InvalidationProgressReceiver` that checks the state and records the keys.
struct Recording {
    expected: Option<InvalidationState>,
    invalidated: Arc<Mutex<HashSet<SkyKey>>>,
}

impl InvalidationProgressReceiver for Recording {
    fn invalidated(&self, sky_key: &SkyKey, state: InvalidationState) {
        if let Some(expected) = self.expected {
            blaze_util::check_state!(state == expected);
        }
        self.invalidated.lock().insert(sky_key.clone());
    }
}

fn recording_receiver(
    expected: Option<InvalidationState>,
) -> (
    Arc<DirtyAndInflightTrackingProgressReceiver>,
    Arc<Mutex<HashSet<SkyKey>>>,
) {
    let invalidated = Arc::new(Mutex::new(HashSet::new()));
    let receiver = Arc::new(DirtyAndInflightTrackingProgressReceiver::new(Arc::new(
        InvalidationProgressReceiverAdapter(Recording {
            expected,
            invalidated: invalidated.clone(),
        }),
    )));
    (receiver, invalidated)
}

fn set_of(keys: &[SkyKey]) -> HashSet<SkyKey> {
    keys.iter().cloned().collect()
}

/// An `InvalidationProgressReceiver` made of a closure.
struct OnInvalidated<F: Fn(&SkyKey, InvalidationState) + Send + Sync>(F);

impl<F: Fn(&SkyKey, InvalidationState) + Send + Sync> InvalidationProgressReceiver
    for OnInvalidated<F>
{
    fn invalidated(&self, sky_key: &SkyKey, state: InvalidationState) {
        (self.0)(sky_key, state)
    }
}

fn receiver_of(
    f: impl Fn(&SkyKey, InvalidationState) + Send + Sync + 'static,
) -> Arc<DirtyAndInflightTrackingProgressReceiver> {
    Arc::new(DirtyAndInflightTrackingProgressReceiver::new(Arc::new(
        InvalidationProgressReceiverAdapter(OnInvalidated(f)),
    )))
}

/// Java: `TestUtils.getRandomSeed()`: 301 unless `TEST_RANDOM_SEED` is set.
// Java: src/test/java/com/google/devtools/build/lib/testutil/TestUtils.java:114 TestUtils.getRandomSeed
fn random_seed() -> i64 {
    match std::env::var("TEST_RANDOM_SEED") {
        Ok(value) if !value.is_empty() => value
            .parse::<i32>()
            .expect("RuntimeException: TEST_RANDOM_SEED must be an integer")
            .into(),
        _ => 301,
    }
}

/// `java.util.Random` with a seed: the JDK's linear congruential generator (a copy of
/// `blaze_remote/tests/util/java_random.rs`, `new` and `nextInt` only).
// PORT: JDK class Random, behaviour from its documented contract; not a port of its source
struct JavaRandom {
    seed: u64,
}

impl JavaRandom {
    const MULTIPLIER: u64 = 0x5DEECE66D;
    const ADDEND: u64 = 0xB;
    const MASK: u64 = (1 << 48) - 1;

    fn new(seed: i64) -> JavaRandom {
        JavaRandom {
            seed: (seed as u64 ^ Self::MULTIPLIER) & Self::MASK,
        }
    }

    fn next(&mut self, bits: u32) -> i32 {
        self.seed = self
            .seed
            .wrapping_mul(Self::MULTIPLIER)
            .wrapping_add(Self::ADDEND)
            & Self::MASK;
        (self.seed >> (48 - bits)) as i64 as i32
    }

    fn next_int(&mut self, bound: i32) -> i32 {
        assert!(bound > 0, "bound must be positive");
        let mut r = self.next(31);
        let m = bound - 1;
        if (bound & m) == 0 {
            r = ((i64::from(bound) * i64::from(r)) >> 31) as i32;
        } else {
            let mut u = r;
            loop {
                r = u % bound;
                if u.wrapping_sub(r).wrapping_add(m) >= 0 {
                    break;
                }
                u = self.next(31);
            }
        }
        r
    }
}

// Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:192 EagerInvalidatorTest.receiverWorks
fn receiver_works(suite: Suite) {
    let f = Fixture::new(suite);
    let (receiver, invalidated) = recording_receiver(Some(f.expected_state()));
    let a_key = nk("a");
    let b_key = nk("b");
    f.tester.set_key(a_key.clone(), "a");
    f.tester.set_key(b_key.clone(), "b");
    f.tester
        .add_dependency_key(k("ab"), a_key.clone())
        .add_dependency_key(k("ab"), b_key.clone());
    f.assert_value_value("ab", "ab");

    f.tester.set_key(a_key.clone(), "c");
    f.invalidate_without_error(&receiver, std::slice::from_ref(&a_key))
        .expect("InterruptedException");
    assert_eq!(*invalidated.lock(), set_of(&[a_key.clone(), k("ab")]));
    f.assert_value_value("ab", "cb");
    f.tester.set_key(b_key.clone(), "d");
    f.invalidate_without_error(&receiver, std::slice::from_ref(&b_key))
        .expect("InterruptedException");
    assert_eq!(*invalidated.lock(), set_of(&[a_key, k("ab"), b_key]));
}

// Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:221 EagerInvalidatorTest.receiverIsNotifiedAboutNodesInError
fn receiver_is_notified_about_nodes_in_error(suite: Suite) {
    let f = Fixture::new(suite);
    let (receiver, invalidated) = recording_receiver(Some(f.expected_state()));
    // Given a graph consisting of two nodes, "a" and "ab" such that "ab" depends on "a",
    // And given "ab" is in error,
    let a_key = nk("a");
    f.tester.set_key(a_key.clone(), "a");
    f.tester
        .add_dependency_key(k("ab"), a_key.clone())
        .set_has_error("ab", true);
    f.eval(false, &[k("ab")]);

    // When "a" is invalidated,
    f.invalidate_without_error(&receiver, std::slice::from_ref(&a_key))
        .expect("InterruptedException");

    // Then the invalidation receiver is notified of both "a" and "ab"'s invalidations.
    assert_eq!(*invalidated.lock(), set_of(&[a_key, k("ab")]));
}

// Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:252 EagerInvalidatorTest.invalidateValuesNotInGraph
fn invalidate_values_not_in_graph(suite: Suite) {
    let f = Fixture::new(suite);
    let (receiver, invalidated) = recording_receiver(Some(InvalidationState::Dirty));
    let a_key = nk("a");
    f.invalidate_without_error(&receiver, std::slice::from_ref(&a_key))
        .expect("InterruptedException");
    assert!(invalidated.lock().is_empty());
    f.tester.set_key(a_key.clone(), "a");
    let r = f.eval(false, std::slice::from_ref(&a_key));
    assert_eq!(*r.get(&N("a")).unwrap(), "a");
    f.invalidate_without_error(&receiver, &[nk("b")])
        .expect("InterruptedException");
    assert!(invalidated.lock().is_empty());
}

// Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:275 EagerInvalidatorTest.invalidatedValuesAreGCedAsExpected
fn invalidated_values_are_gced_as_expected(suite: Suite) {
    let f = Fixture::new(suite);
    let key = nk("a");
    f.tester.set_key(key.clone(), "heavy");
    let r = f.eval(false, std::slice::from_ref(&key));
    // Java: a WeakReference to the HeavyValue.
    let weak_ref = Arc::downgrade(r.get_dyn(&key).unwrap());
    drop(r);
    f.invalidate(&null_receiver(), std::slice::from_ref(&key))
        .expect("InterruptedException");
    // Java: tester = null; heavyValue = null (the tester's constant is a copy here).
    if f.gc_expected() {
        assert!(weak_ref.upgrade().is_none());
    } else {
        assert!(weak_ref.upgrade().is_some());
    }
}

// Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:299 EagerInvalidatorTest.reverseDepsConsistent
fn reverse_deps_consistent(suite: Suite) {
    let f = Fixture::new(suite);
    f.tester.set("a", "a").set("b", "b").set("c", "c");
    let ab_key = nk("ab");
    f.tester
        .add_dependency_key(ab_key.clone(), k("a"))
        .add_dependency_key(ab_key.clone(), k("b"));
    f.tester.add_dependency("bc", "b").add_dependency("bc", "c");
    f.tester
        .add_dependency_key(k("ab_c"), ab_key.clone())
        .add_dependency("ab_c", "c");
    f.eval(false, &[k("ab_c"), k("bc")]);

    assert_eq!(
        f.reverse_deps_for_done_entry(&k("a")),
        set_of(std::slice::from_ref(&ab_key))
    );
    assert_eq!(
        f.reverse_deps_for_done_entry(&k("b")),
        set_of(&[ab_key.clone(), k("bc")])
    );
    assert_eq!(
        f.reverse_deps_for_done_entry(&k("c")),
        set_of(&[k("ab_c"), k("bc")])
    );

    f.invalidate_without_error(&null_receiver(), std::slice::from_ref(&ab_key))
        .expect("InterruptedException");
    f.eval(false, &[]);

    // The graph values should be gone.
    assert!(f.is_invalidated(&ab_key));
    assert!(f.is_invalidated(&k("abc")));

    // The reverse deps to ab and ab_c should have been removed if reverse deps are cleared.
    let mut reverse_deps = HashSet::new();
    if f.reverse_deps_present() {
        reverse_deps.insert(ab_key.clone());
    }
    assert_eq!(f.reverse_deps_for_done_entry(&k("a")), reverse_deps);
    reverse_deps.insert(k("bc"));
    assert_eq!(f.reverse_deps_for_done_entry(&k("b")), reverse_deps);
    reverse_deps.clear();
    if f.reverse_deps_present() {
        reverse_deps.insert(k("ab_c"));
    }
    reverse_deps.insert(k("bc"));
    assert_eq!(f.reverse_deps_for_done_entry(&k("c")), reverse_deps);
}

// Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:424 EagerInvalidatorTest.deepGraph
fn deep_graph(suite: Suite) {
    let f = Fixture::new(suite);
    let depth = 1 << 15;
    let leaf_key = nk(leak(depth.to_string()));
    for i in 0..depth {
        let dep = if i + 1 == depth {
            leaf_key.clone()
        } else {
            k(leak((i + 1).to_string()))
        };
        f.tester.add_dependency_key(k(leak(i.to_string())), dep);
    }
    f.tester.set_key(leaf_key.clone(), "leaf");
    // PORT: Java evaluates "0" at once. The blocking engine would hold a thread per
    // `max_inline_depth` levels of the chain (1024 nested threads), so the chain is built from
    // the bottom in steps of 16 levels; the graph (deps and reverse deps) is the same.
    for i in (0..depth).rev().step_by(16) {
        f.eval(false, &[k(leak(i.to_string()))]);
    }
    f.eval(false, &[k("0")]);
    f.invalidate_without_error(&null_receiver(), &[leaf_key])
        .expect("InterruptedException");
}

// Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:474 EagerInvalidatorTest.allNodesProcessed
fn all_nodes_processed(suite: Suite) {
    let f = Fixture::new(suite);
    // Java: InvalidatingNodeVisitor.DEFAULT_THREAD_COUNT (the number of processors).
    let default_thread_count = std::thread::available_parallelism().map_or(4, |n| n.get());
    let keys_to_delete: Vec<SkyKey> = (0..default_thread_count - 1)
        .map(|i| nk(leak(format!("key{i}"))))
        .collect();
    f.invalidate(&null_receiver(), &keys_to_delete)
        .expect("InterruptedException");
    assert!(f.state_is_empty());
}

// Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:486 EagerInvalidatorTest.deletingInsideForkJoinPoolWorks
// PORT: Java's `submit(...).get()` is an `execute` here whose result comes back on a channel;
// the outer pool is shut down at the end (Java leaves it to idle out).
fn deleting_inside_fork_join_pool_works(suite: Suite) {
    use blaze_util::concurrent::executor::{Executor, ExecutorService};
    use blaze_util::concurrent::fork_join_pool::{
        DefaultForkJoinWorkerThreadFactory, ForkJoinPool,
    };
    let f = Arc::new(Fixture::new(suite));
    let outer_pool = ForkJoinPool::with_factory(
        1,
        Box::new(DefaultForkJoinWorkerThreadFactory::new()),
        false,
    );
    let (sender, receiver) = std::sync::mpsc::channel();
    let f2 = f.clone();
    outer_pool.execute(Box::new(move || {
        let result = f2.invalidate(&null_receiver(), &[nk("a")]);
        sender.send(result).unwrap();
    }));
    match receiver
        .recv()
        .expect("ExecutionException: the task did not finish")
    {
        Ok(()) => {}
        Err(InterruptedException) => panic!("IllegalStateException: InterruptedException"),
    }
    outer_pool.shutdown();
}

// Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:349 EagerInvalidatorTest.interruptChild
fn interrupt_child(suite: Suite) {
    let f = Fixture::new(suite);
    let num_values = 50; // More values than the invalidator has threads.
    let mut family = Vec::with_capacity(num_values);
    let child = nk("child");
    f.tester.set_key(child.clone(), "child");
    family.push(child.clone());
    for i in 1..num_values {
        let member = k(leak(i.to_string()));
        // CONCATENATE is the tester's default computer.
        f.tester
            .add_dependency_key(member.clone(), family[i - 1].clone());
        family.push(member);
    }
    let parent = k("parent");
    f.tester
        .add_dependency_key(parent.clone(), family[num_values - 1].clone());
    f.eval(false, std::slice::from_ref(&parent));
    let main_thread = ThreadInterrupt::current();
    let bad_key: Arc<Mutex<Option<SkyKey>>> = Arc::new(Mutex::new(None));
    let receiver = {
        let child = child.clone();
        let bad_key = bad_key.clone();
        let visitor = f.visitor_interruption_latch.clone();
        receiver_of(move |sky_key, _state| {
            if *sky_key == child {
                // Interrupt on the very first invalidate
                main_thread.interrupt();
            } else if sky_key.function_name() != <T as Key>::FUNCTION {
                // All other invalidations should have the GraphTester's key type.
                // Exceptions thrown here may be silently dropped, so keep track of errors
                // ourselves.
                *bad_key.lock() = Some(sky_key.clone());
            }
            match interruption_latch(&visitor).await_timeout(Duration::from_secs(2 * 60 * 60)) {
                Ok(released) => assert!(released),
                // We may well have thrown here because by the time we try to await, the main
                // thread is already interrupted.
                Err(InterruptedException) => thread_interrupt::interrupt_current(),
            }
        })
    };
    assert!(
        f.invalidate_without_error(&receiver, std::slice::from_ref(&child))
            .is_err()
    );
    assert_eq!(*bad_key.lock(), None);
    assert!(!f.state_is_empty());
    let invalidated = Arc::new(Mutex::new(HashSet::new()));
    assert!(!f.is_invalidated(&parent));
    assert!(
        f.ev.graph
            .get_if_present(&parent)
            .unwrap()
            .lock()
            .entry
            .get_value()
            .is_some()
    );
    let receiver2 = {
        let invalidated = invalidated.clone();
        receiver_of(move |sky_key, _state| {
            invalidated.lock().insert(sky_key.clone());
        })
    };
    f.invalidate_without_error(&receiver2, &[])
        .expect("InterruptedException");
    assert!(invalidated.lock().contains(&parent));
    assert!(f.invalidations_for_testing().is_empty());

    // Regression test coverage:
    // "all pending values are marked changed on interrupt".
    assert!(f.is_invalidated(&child));
    f.assert_changed(&child);
    for member in &family[1..] {
        f.assert_dirty_and_not_changed(member);
    }
    f.assert_dirty_and_not_changed(&parent);
    f.assert_no_awaiter_errors();
}

// Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:502 EagerInvalidatorTest.interruptRecoversNextTime
fn interrupt_recovers_next_time(suite: Suite) {
    let f = Fixture::new(suite);
    let dep = nk("dep");
    let to_delete = nk("top");
    f.tester
        .add_dependency_key(to_delete.clone(), dep.clone())
        .with_key(to_delete.clone(), |s| s.value = Some("top".to_string()));
    f.tester.set_key(dep, "dep");
    f.eval(false, std::slice::from_ref(&to_delete));
    let main_thread = ThreadInterrupt::current();
    let receiver = {
        let visitor = f.visitor_interruption_latch.clone();
        let errors = f.awaiter_errors.clone();
        receiver_of(move |_sky_key, _state| {
            main_thread.interrupt();
            // Wait for the main thread to be interrupted uninterruptibly, because the
            // main thread is going to interrupt us, and we don't want to get into an
            // interrupt fight. Only if we get interrupted without the main thread also
            // being interrupted will this throw an InterruptedException.
            await_latch_and_track_exceptions(
                &errors,
                &interruption_latch(&visitor),
                "Main thread was not interrupted",
            );
        })
    };
    assert!(
        f.invalidate_without_error(&receiver, std::slice::from_ref(&to_delete))
            .is_err()
    );
    f.invalidate_without_error(&null_receiver(), &[])
        .expect("InterruptedException");
    f.eval(false, std::slice::from_ref(&to_delete));
    f.invalidate_without_error(&null_receiver(), std::slice::from_ref(&to_delete))
        .expect("InterruptedException");
    f.eval(false, std::slice::from_ref(&to_delete));
    f.assert_no_awaiter_errors();
}

// Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:538 EagerInvalidatorTest.interruptThreadInReceiver
fn interrupt_thread_in_receiver(suite: Suite) {
    let f = Fixture::new(suite);
    let mut random = JavaRandom::new(random_seed());
    let graph_size = 1000;
    let tries = 5;
    let values = f.construct_large_graph(graph_size);
    f.eval(false, &values);
    let main_thread = ThreadInterrupt::current();
    for run in 0..tries + 1 {
        let values_to_invalidate = f.get_values_to_invalidate(&values);
        // Find how many invalidations will actually be enqueued for invalidation in the first
        // round, so that we can interrupt before all of them are done.
        let pending = f.invalidations_for_testing();
        let mut valid_values_to_do = values_to_invalidate.difference(&pending).count();
        for pair in &pending {
            if !f.is_invalidated(&pair.0) {
                valid_values_to_do += 1;
            }
        }
        let count_down_start = if valid_values_to_do > 0 {
            random.next_int(i32::try_from(valid_values_to_do).unwrap())
        } else {
            0
        };
        let count_down_to_interrupt = Arc::new(CountDownLatch::new(count_down_start as u64));
        // Make sure final invalidation finishes.
        let receiver = if run == tries {
            null_receiver()
        } else {
            let main_thread = main_thread.clone();
            let visitor = f.visitor_interruption_latch.clone();
            let errors = f.awaiter_errors.clone();
            receiver_of(move |_sky_key, _state| {
                count_down_to_interrupt.count_down();
                if count_down_to_interrupt.get_count() == 0 {
                    main_thread.interrupt();
                    // Wait for the main thread to be interrupted uninterruptibly, because the
                    // main thread is going to interrupt us, and we don't want to get into an
                    // interrupt fight. Only if we get interrupted without the main thread also
                    // being interrupted will this throw an InterruptedException.
                    await_latch_and_track_exceptions(
                        &errors,
                        &interruption_latch(&visitor),
                        "Main thread was not interrupted",
                    );
                }
            })
        };
        // PORT: Java passes the keys as a `HashSet`'s array (its iteration order); here they go
        // in the order of `values`, once each.
        let keys: Vec<SkyKey> = values
            .iter()
            .filter(|key| {
                values_to_invalidate.contains(&((*key).clone(), f.default_invalidation_type()))
            })
            .cloned()
            .collect();
        match f.invalidate(&receiver, &keys) {
            Ok(()) => assert!(f.invalidations_for_testing().is_empty()),
            Err(InterruptedException) => assert!(run < tries),
        }
        if f.state_is_empty() {
            // Ran out of values to invalidate.
            break;
        }
    }

    f.eval(false, &values);
    f.assert_no_awaiter_errors();
}

macro_rules! suite_tests {
    ($($name:ident: $deleting:ident, $dirtying:ident;)*) => {
        $(
            #[test]
            fn $deleting() {
                $name(Suite::Deleting)
            }
            #[test]
            fn $dirtying() {
                $name(Suite::Dirtying)
            }
        )*
    };
}

suite_tests! {
    receiver_works: receiver_works_deleting, receiver_works_dirtying;
    receiver_is_notified_about_nodes_in_error:
        receiver_is_notified_about_nodes_in_error_deleting,
        receiver_is_notified_about_nodes_in_error_dirtying;
    invalidate_values_not_in_graph:
        invalidate_values_not_in_graph_deleting, invalidate_values_not_in_graph_dirtying;
    invalidated_values_are_gced_as_expected:
        invalidated_values_are_gced_as_expected_deleting,
        invalidated_values_are_gced_as_expected_dirtying;
    reverse_deps_consistent: reverse_deps_consistent_deleting, reverse_deps_consistent_dirtying;
    deep_graph: deep_graph_deleting, deep_graph_dirtying;
    all_nodes_processed: all_nodes_processed_deleting, all_nodes_processed_dirtying;
    deleting_inside_fork_join_pool_works:
        deleting_inside_fork_join_pool_works_deleting,
        deleting_inside_fork_join_pool_works_dirtying;
    interrupt_child: interrupt_child_deleting, interrupt_child_dirtying;
    interrupt_recovers_next_time:
        interrupt_recovers_next_time_deleting, interrupt_recovers_next_time_dirtying;
    interrupt_thread_in_receiver:
        interrupt_thread_in_receiver_deleting, interrupt_thread_in_receiver_dirtying;
}

// Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:730 DeletingInvalidatorTest.dirtyTrackingProgressReceiverWorksWithDeletingInvalidator
#[test]
fn dirty_tracking_progress_receiver_works_with_deleting_invalidator() {
    let f = Fixture::new(Suite::Deleting);
    f.setup_invalidatable_graph();
    let receiver = null_receiver();

    // Dirty the node, and ensure that the tracker is aware of it:
    let diff = vec![nk("a")];
    let mut state1 = crate::invalidation::InvalidationState::dirtying();
    EagerInvalidator::create_invalidating_visitor_if_needed(
        &f.ev.graph,
        diff.clone(),
        &receiver,
        &mut state1,
    )
    .expect("NullPointerException")
    .run()
    .expect("InterruptedException");
    assert_eq!(
        receiver.get_unenqueued_dirty_keys(),
        set_of(&[diff[0].clone(), k("ab")])
    );

    // Delete the node, and ensure that the tracker is no longer tracking it:
    let State::Deleting(state) = &mut *f.state.lock() else {
        unreachable!()
    };
    EagerInvalidator::create_deleting_visitor_if_needed(&f.ev.graph, diff, &receiver, state, true)
        .expect("NullPointerException")
        .run()
        .expect("InterruptedException");
    assert!(receiver.get_unenqueued_dirty_keys().is_empty());
}

// Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:802 DirtyingInvalidatorTest.dirtyTrackingProgressReceiverWorksWithDirtyingInvalidator
#[test]
fn dirty_tracking_progress_receiver_works_with_dirtying_invalidator() {
    let f = Fixture::new(Suite::Dirtying);
    f.setup_invalidatable_graph();
    let receiver = null_receiver();

    // Dirty the node, and ensure that the tracker is aware of it:
    f.invalidate(&receiver, &[nk("a")])
        .expect("InterruptedException");
    assert_eq!(receiver.get_unenqueued_dirty_keys().len(), 2);
}

/// The pending visitations Java's `getValuesToInvalidate` builds have the suite's type.
#[test]
fn default_invalidation_types() {
    // Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:650 DeletingInvalidatorTest.defaultInvalidationType
    let mut deleting = DeletingInvalidationState::new();
    deleting.update([nk("a")]);
    assert_eq!(
        deleting.get_invalidations_for_testing(),
        HashSet::from([(nk("a"), InvalidationType::Deleted)])
    );
    // Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:792 DirtyingInvalidatorTest.defaultInvalidationType
    let mut dirtying = crate::invalidation::InvalidationState::dirtying();
    dirtying.update([nk("a")]);
    assert_eq!(
        dirtying.get_invalidations_for_testing(),
        HashSet::from([(nk("a"), InvalidationType::Changed)])
    );
}

/// A key of `interruptDuringRewind_parentAlreadySignaled` (Java's `GraphTester.skyKey`), whose
/// functions return a `Reset`, which the tester's builders cannot; its value is a `String`.
#[derive(Clone, PartialEq, Eq, Hash)]
struct RewindKey(&'static str);

impl fmt::Debug for RewindKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl Key for RewindKey {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("EAGER_INVALIDATOR_REWIND_TEST");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
}

/// Java: the test's `(key, otherKeys, inconsistency) -> {}` ("Tolerate inconsistencies").
struct ToleratingReceiver;

impl crate::graph_inconsistency_receiver::GraphInconsistencyReceiver for ToleratingReceiver {
    fn note_inconsistency_and_maybe_throw(
        &self,
        _key: &SkyKey,
        _other_keys: Option<&[SkyKey]>,
        _inconsistency: crate::graph_inconsistency_receiver::Inconsistency,
    ) {
    }
}

/// Regression test for b/316606228: the evaluation of `top1` is interrupted after `dep` signaled
/// it, while `top2` rewound `dep`, which never completes; deleting `top1`, then `dep`, works.
// Java: src/test/java/com/google/devtools/build/skyframe/EagerInvalidatorTest.java:666 DeletingInvalidatorTest.interruptDuringRewind_parentAlreadySignaled
#[test]
fn interrupt_during_rewind_parent_already_signaled() {
    use crate::reset::Reset;
    use std::sync::atomic::{AtomicBool, Ordering};

    let top1 = SkyKey::new(RewindKey("top1"));
    let top2 = SkyKey::new(RewindKey("top2"));
    let dep = SkyKey::new(RewindKey("dep"));
    let dep_done_observed_by_top1 = Latch::new(1);
    let top2_reset = Latch::new(1);
    // Java: top2's function's `alreadyReset` field.
    let already_reset = AtomicBool::new(false);
    let function = {
        let (top2, dep) = (top2.clone(), dep.clone());
        let (dep_done_observed_by_top1, top2_reset) =
            (dep_done_observed_by_top1.clone(), top2_reset.clone());
        move |key: &SkyKey, env: &mut Environment<'_>| -> ComputeResult {
            match key.downcast::<RewindKey>().expect("a RewindKey").0 {
                "top1" => {
                    if env.get_value_dyn(&dep)?.is_none() {
                        return Ok(None);
                    }
                    dep_done_observed_by_top1.count_down();
                    top2_reset.wait("top2 was not reset");
                    Err(Interrupted.into())
                }
                "top2" => {
                    if already_reset.load(Ordering::SeqCst) {
                        top2_reset.count_down();
                        return Err(Interrupted.into());
                    }
                    if env.get_value_dyn(&dep)?.is_none() {
                        return Ok(None);
                    }
                    dep_done_observed_by_top1.wait("top1 did not observe dep done");
                    already_reset.store(true, Ordering::SeqCst);
                    let mut rewind_graph = Reset::new_rewind_graph_for(top2.clone());
                    rewind_graph.put_edge(top2.clone(), dep.clone());
                    Ok(Some(Arc::new(Reset::of(rewind_graph)) as SkyValue))
                }
                // Java: setConstantValue(new StringValue("depVal")).
                "dep" => Ok(Some(Arc::new("depVal".to_string()) as SkyValue)),
                other => unreachable!("no function for {other}"),
            }
        }
    };
    // Java: graph = new InMemoryGraphImpl(); eval(false, <tolerating receiver>, top1, top2).
    let ev = EvaluatorBuilder::new()
        .graph_inconsistency_receiver(Arc::new(ToleratingReceiver))
        .function(RewindKey::FUNCTION, function)
        .build();
    let f = Fixture::with_evaluator(Suite::Deleting, new_tester(), ev);

    assert_eq!(
        f.ev.evaluate(&[top1.clone(), top2.clone()], &ctx(false, 4))
            .err(),
        Some(Interrupted)
    );

    // Split invalidation into two calls to guarantee that top1 is visited before dep. In
    // practice, deletion is done in a single parallel traversal, but the crash from b/316606228
    // only reproduces when visiting in this order.
    f.invalidate_without_error(&null_receiver(), &[top1])
        .expect("InterruptedException");
    f.invalidate_without_error(&null_receiver(), &[dep])
        .expect("InterruptedException");
}
