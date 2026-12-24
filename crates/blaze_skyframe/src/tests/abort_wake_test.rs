//! A function blocked in a dependency request (or on a future) whose wait ends after the node's
//! re-run could no longer start in Java (restart plan erratum 15, review A-4 of 2026-12-22).
//!
//! PORT: no JUnit counterpart. Java's function never waits: it reads null, its run goes on to its
//! end, and its re-run with the dep's value is dropped once the visitor prevents new evaluations
//! (NodeEntryVisitor.java:234-238) or blocks new actions (AbstractQueueVisitor.java:429-433,
//! :489-491). These tests check that the blocking engine's woken run is that first run and not
//! the re-run: the dep reads missing (or interrupted), and the node is not committed. The last
//! test guards the other half: what the run requests after the wake is registered, as Java's
//! first run registers it (AbstractParallelEvaluator.java:696, :762-771). It passes before and
//! after the change and is not a judge of it.

use super::*;
use crate::graph_listener::{Context as ListenerContext, EventType, Order};
use crate::node_entry::NodeEntry as _;
use blaze_util::concurrent::count_down_latch::CountDownLatch;
use blaze_util::concurrent::executor::{Executor, ExecutorService, Runnable};
use blaze_util::concurrent::listenable_future::{ListenableFuture, SettableFuture};
use blaze_util::concurrent::quiescing_executor::QuiescingExecutor;
use blaze_util::thread_interrupt::InterruptedException;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct WakeParent(u32);
impl Key for WakeParent {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("ABORT_WAKE_PARENT");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct WakeChild(u32);
impl Key for WakeChild {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("ABORT_WAKE_CHILD");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct WakeError(u32);
impl Key for WakeError {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("ABORT_WAKE_ERROR");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
}

#[derive(Debug, Clone, PartialEq)]
struct WakeFailure;
impl fmt::Display for WakeFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "wake failure")
    }
}
impl std::error::Error for WakeFailure {}

/// Runs `f` on a thread and fails the test if it has not returned after a minute.
fn within_a_minute<R: Send + 'static>(f: impl FnOnce() -> R + Send + 'static) -> R {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(Duration::from_secs(60))
        .expect("the evaluation failed or hung")
}

/// What the parent's request of its child returned: `Some(true)` the child's value, `Some(false)`
/// missing.
type Seen = Arc<Mutex<Option<bool>>>;

/// The parent requests its child and records what it read; it returns the child's value.
fn parent_reading_its_child(
    seen: Seen,
) -> impl Fn(&WakeParent, &mut Environment<'_>) -> Result<Option<String>, ComputeError>
+ Send
+ Sync
+ 'static {
    move |_, env| {
        let child = env.get_value(WakeChild(0))?;
        *seen.lock() = Some(child.is_some());
        Ok(child.map(|v| format!("parent of {v}")))
    }
}

/// The child finishes with a value after the evaluation is interrupted (it sets the interrupt
/// itself, before it returns). Its parent's re-run would not start in Java (an interrupted
/// visitor blocks new actions, AbstractQueueVisitor.java:490): the parent reads the child as
/// interrupted, is not committed, ends as an interrupted node, and is deleted by the next
/// evaluation as a node left in flight (AbstractInMemoryMemoizingEvaluator.java:131-134).
#[test]
fn a_dep_done_after_an_interrupt_reads_interrupted_and_its_parent_stays_in_flight() {
    let seen: Seen = Arc::default();
    let interrupt: Arc<OnceLock<Arc<AtomicBool>>> = Arc::default();
    let (seen_by_test, interrupt_for_child) = (seen.clone(), interrupt.clone());
    let (outcome, committed_after, node_after) = within_a_minute(move || {
        let ev = EvaluatorBuilder::new()
            .typed_function::<WakeParent, _>(parent_reading_its_child(seen))
            .typed_function::<WakeChild, _>(move |k, _| {
                if k.0 == 0 {
                    interrupt_for_child
                        .get()
                        .expect("set before the evaluation")
                        .store(true, Ordering::SeqCst);
                }
                Ok(Some(format!("child {}", k.0)))
            })
            .build();
        interrupt
            .set(ev.interrupt_flag())
            .expect("set once before the evaluation");
        let outcome = ev
            .evaluate(&[SkyKey::new(WakeParent(0))], &ctx(false, 2))
            .map(|_| ());
        let committed_after = ev.get_existing_value(&SkyKey::new(WakeParent(0))).is_some();
        // The next evaluation deletes the nodes the last one left in flight.
        ev.evaluate(&[SkyKey::new(WakeChild(1))], &ctx(false, 2))
            .expect("not interrupted");
        let node_after = ev.node(&SkyKey::new(WakeParent(0))).is_some();
        (outcome, committed_after, node_after)
    });
    assert_eq!(
        *seen_by_test.lock(),
        Some(false),
        "the parent read its child's value"
    );
    assert!(outcome.is_err(), "the evaluation was interrupted");
    assert!(!committed_after, "the parent was committed");
    assert!(
        !node_after,
        "the parent was not deleted as a node left in flight"
    );
}

/// An executor whose `block_new_actions` also answers a flag the test sets: Java's visitor
/// blocks new actions after an unhandled throwable with FAIL_FAST (AbstractQueueVisitor.java:
/// 489-491); the flag stands for that state without a throwable that ends the evaluation.
struct BlockingExecutor {
    inner: blaze_util::concurrent::abstract_queue_visitor::AbstractQueueVisitor,
    block: Arc<AtomicBool>,
}

impl Executor for BlockingExecutor {
    fn execute(&self, command: Runnable) {
        Executor::execute(&self.inner, command);
    }
}

impl QuiescingExecutor for BlockingExecutor {
    fn await_quiescence(&self, interrupt_workers: bool) -> Result<(), InterruptedException> {
        QuiescingExecutor::await_quiescence(&self.inner, interrupt_workers)
    }

    fn await_quiescence_without_shutdown(
        &self,
        interrupt_workers: bool,
    ) -> Result<(), InterruptedException> {
        QuiescingExecutor::await_quiescence_without_shutdown(&self.inner, interrupt_workers)
    }

    fn depend_on_future(
        &self,
        future: Arc<dyn ListenableFuture>,
    ) -> Result<(), InterruptedException> {
        QuiescingExecutor::depend_on_future(&self.inner, future)
    }

    fn get_exception_latch_for_testing_only(&self) -> Arc<CountDownLatch> {
        QuiescingExecutor::get_exception_latch_for_testing_only(&self.inner)
    }

    fn get_interruption_latch_for_testing_only(&self) -> Arc<CountDownLatch> {
        QuiescingExecutor::get_interruption_latch_for_testing_only(&self.inner)
    }

    fn block_new_actions(&self) -> bool {
        self.block.load(Ordering::SeqCst) || QuiescingExecutor::block_new_actions(&self.inner)
    }

    fn has_catastrophe(&self) -> bool {
        QuiescingExecutor::has_catastrophe(&self.inner)
    }

    fn executor_services(&self) -> Vec<Arc<dyn ExecutorService>> {
        QuiescingExecutor::executor_services(&self.inner)
    }
}

/// The child finishes with a value after the visitor blocks new actions (the evaluation itself
/// has not failed). Its parent's re-run would return unrun in Java (AbstractQueueVisitor.java:
/// 429-433): the parent reads the child as missing and is not committed.
#[test]
fn a_dep_done_after_the_visitor_blocks_new_actions_reads_missing() {
    let seen: Seen = Arc::default();
    let block = Arc::new(AtomicBool::new(false));
    let (seen_by_test, block_for_child) = (seen.clone(), block.clone());
    let committed = within_a_minute(move || {
        let executor: Arc<dyn QuiescingExecutor> = Arc::new(BlockingExecutor {
            inner: blaze_util::concurrent::abstract_queue_visitor::AbstractQueueVisitor::create(
                "abort-wake",
                4,
                Arc::new(ParallelEvaluatorErrorClassifier::instance()),
            ),
            block: block.clone(),
        });
        let ev = EvaluatorBuilder::new()
            .typed_function::<WakeParent, _>(parent_reading_its_child(seen))
            .typed_function::<WakeChild, _>(move |k, _| {
                block_for_child.store(true, Ordering::SeqCst);
                Ok(Some(format!("child {}", k.0)))
            })
            .build();
        let ctx = EvaluationContext {
            executor: Some(executor),
            ..ctx(false, 4)
        };
        // The evaluation's own end is not what this test reads: with the flag and no throwable,
        // it is a state Java does not reach.
        let _ = catch_unwind(AssertUnwindSafe(|| {
            ev.evaluate(&[SkyKey::new(WakeParent(0))], &ctx)
        }));
        block.store(false, Ordering::SeqCst);
        ev.get_existing_value(&SkyKey::new(WakeParent(0))).is_some()
    });
    assert_eq!(
        *seen_by_test.lock(),
        Some(false),
        "the parent read its child's value"
    );
    assert!(!committed, "the parent was committed");
}

/// The parent waits for a future that completes after the evaluation failed (no keep_going): it
/// is completed when the error is committed, after the evaluation prevents new evaluations.
/// Java's `dependOnFuture` does not wait: the future is an external dep, values are missing, and
/// the run returns null; its re-run, enqueued when the future completes
/// (NodeEntryVisitor.java:161-169), is dropped (:234-238). The call returns `Ok` with values
/// missing and the parent is not committed (step A-4b).
#[test]
fn a_future_completed_after_the_abort_is_an_external_dep_with_values_missing() {
    let future = SettableFuture::create();
    let waiting = Arc::new(CountDownLatch::new(1));
    let ended: Arc<Mutex<Option<(bool, bool)>>> = Arc::default();
    let ended_by_test = ended.clone();
    let committed = within_a_minute(move || {
        let (future_for_parent, waiting_for_parent, waiting_for_error) =
            (future.clone(), waiting.clone(), waiting.clone());
        let ev = EvaluatorBuilder::new()
            .typed_function::<WakeParent, _>(move |_, env| {
                waiting_for_parent.count_down();
                let r = env.depend_on_future(future_for_parent.clone());
                *ended.lock() = Some((r.is_ok(), env.values_missing()));
                r?;
                if env.values_missing() {
                    return Ok(None);
                }
                Ok(Some("parent".to_owned()))
            })
            .typed_function::<WakeError, _>(move |_, _| {
                waiting_for_error.await_().expect("the parent counts down");
                // The parent is in its wait by then.
                std::thread::sleep(Duration::from_millis(200));
                Err(SkyFunctionException::persistent(WakeFailure).into())
            })
            .build();
        {
            let future = future.clone();
            ev.graph.listeners_for_testing.inject(Arc::new(
                move |key: &SkyKey, event_type: EventType, order: Order, _: &ListenerContext| {
                    if *key == SkyKey::new(WakeError(0))
                        && event_type == EventType::SetValue
                        && order == Order::After
                    {
                        future.set();
                    }
                },
            ));
        }
        let r = eval(
            &ev,
            false,
            4,
            &[SkyKey::new(WakeParent(0)), SkyKey::new(WakeError(0))],
        );
        assert!(r.has_error(), "{r:?}");
        ev.get_existing_value(&SkyKey::new(WakeParent(0))).is_some()
    });
    assert_eq!(
        *ended_by_test.lock(),
        Some((true, true)),
        "the call did not return Ok with values missing after the abort"
    );
    assert!(!committed, "the parent was committed");
}

/// The parent waits for a future that completes after the visitor blocks new actions (the
/// evaluation itself has not failed): Java's re-run, enqueued when the future completes
/// (NodeEntryVisitor.java:161-169), is a task of that visitor and returns unrun
/// (AbstractQueueVisitor.java:429-433). As after an abort, the call returns `Ok` with values
/// missing and the parent is not committed (step A-4b).
#[test]
fn a_future_completed_after_the_visitor_blocks_new_actions_is_an_external_dep_with_values_missing()
{
    let future = SettableFuture::create();
    let waiting = Arc::new(CountDownLatch::new(1));
    let block = Arc::new(AtomicBool::new(false));
    let ended: Arc<Mutex<Option<(bool, bool)>>> = Arc::default();
    let ended_by_test = ended.clone();
    let committed = within_a_minute(move || {
        let executor: Arc<dyn QuiescingExecutor> = Arc::new(BlockingExecutor {
            inner: blaze_util::concurrent::abstract_queue_visitor::AbstractQueueVisitor::create(
                "abort-wake-future",
                4,
                Arc::new(ParallelEvaluatorErrorClassifier::instance()),
            ),
            block: block.clone(),
        });
        let (future_for_parent, future_for_child) = (future.clone(), future.clone());
        let (waiting_for_parent, waiting_for_child) = (waiting.clone(), waiting.clone());
        let block_for_child = block.clone();
        let ev = EvaluatorBuilder::new()
            .typed_function::<WakeParent, _>(move |_, env| {
                waiting_for_parent.count_down();
                let r = env.depend_on_future(future_for_parent.clone());
                *ended.lock() = Some((r.is_ok(), env.values_missing()));
                r?;
                if env.values_missing() {
                    return Ok(None);
                }
                Ok(Some("parent".to_owned()))
            })
            .typed_function::<WakeChild, _>(move |k, _| {
                waiting_for_child.await_().expect("the parent counts down");
                // The parent is in its wait by then.
                std::thread::sleep(Duration::from_millis(200));
                block_for_child.store(true, Ordering::SeqCst);
                future_for_child.set();
                Ok(Some(format!("child {}", k.0)))
            })
            .build();
        let ctx = EvaluationContext {
            executor: Some(executor),
            ..ctx(false, 4)
        };
        // As in the test above, the evaluation's own end is not what this test reads.
        let _ = catch_unwind(AssertUnwindSafe(|| {
            ev.evaluate(
                &[SkyKey::new(WakeParent(0)), SkyKey::new(WakeChild(0))],
                &ctx,
            )
        }));
        block.store(false, Ordering::SeqCst);
        ev.get_existing_value(&SkyKey::new(WakeParent(0))).is_some()
    });
    assert_eq!(
        *ended_by_test.lock(),
        Some((true, true)),
        "the call did not return Ok with values missing after the visitor blocked new actions"
    );
    assert!(!committed, "the parent was committed");
}

/// Guard, not a judge of the A-4 step (it passes before and after it): what the woken run
/// requests after the evaluation failed is registered, as Java's first run registers every dep it
/// requests, done or not (AbstractParallelEvaluator.java:696, :762-771; the child in error, :640-
/// 644). The parent waits for its child, which finishes after the error is committed; the parent
/// then requests the node in error. Its edge to that node is in the graph.
#[test]
fn a_request_after_the_wake_under_the_abort_registers_its_dep() {
    let error_committed = Arc::new(CountDownLatch::new(1));
    let child_started = Arc::new(CountDownLatch::new(1));
    let (deps_of_parent, rdeps_of_error) = within_a_minute(move || {
        let (committed_for_child, started_for_child, started_for_error) = (
            error_committed.clone(),
            child_started.clone(),
            child_started.clone(),
        );
        let ev = EvaluatorBuilder::new()
            .typed_function::<WakeParent, _>(|_, env| {
                let child = env.get_value(WakeChild(0))?;
                assert!(child.is_none(), "the child reads missing after the abort");
                let error = env.get_value(WakeError(0))?;
                assert!(error.is_none(), "the node in error has no value");
                Ok(None)
            })
            .typed_function::<WakeChild, _>(move |_, _| {
                started_for_child.count_down();
                committed_for_child
                    .await_()
                    .expect("the error is committed");
                Ok(Some("child".to_owned()))
            })
            .typed_function::<WakeError, _>(move |_, _| {
                started_for_error.await_().expect("the child starts");
                Err(SkyFunctionException::persistent(WakeFailure).into())
            })
            .build();
        {
            let error_committed = error_committed.clone();
            ev.graph.listeners_for_testing.inject(Arc::new(
                move |key: &SkyKey, event_type: EventType, order: Order, _: &ListenerContext| {
                    if *key == SkyKey::new(WakeError(0))
                        && event_type == EventType::SetValue
                        && order == Order::After
                    {
                        error_committed.count_down();
                    }
                },
            ));
        }
        let r = eval(
            &ev,
            false,
            4,
            &[SkyKey::new(WakeParent(0)), SkyKey::new(WakeError(0))],
        );
        assert!(r.has_error(), "{r:?}");
        let parent = ev
            .node(&SkyKey::new(WakeParent(0)))
            .expect("the parent's node");
        let deps_of_parent: Vec<SkyKey> = parent
            .lock()
            .entry
            .get_temporary_direct_deps()
            .get_all_elements_as_iterable()
            .cloned()
            .collect();
        let error = ev
            .node(&SkyKey::new(WakeError(0)))
            .expect("the error's node");
        let rdeps_of_error = error.lock().entry.get_reverse_deps_for_done_entry();
        (deps_of_parent, rdeps_of_error)
    });
    assert!(
        deps_of_parent.contains(&SkyKey::new(WakeError(0))),
        "{deps_of_parent:?}"
    );
    assert!(
        rdeps_of_error.contains(&SkyKey::new(WakeParent(0))),
        "{rdeps_of_error:?}"
    );
}

/// The parent registers the key in error without waiting for it (`lookup_deferring`, Java's
/// `getValue` returning null for a dep that is not done), then depends on a future that completes
/// when the error is committed. Java's run returns null with the dep and the future registered
/// (AbstractParallelEvaluator.java:696, :722-724, :762-771, :777), so the parent is in flight,
/// awaiting its deps, and error bubbling from the root in error goes up to it
/// (ParallelEvaluator.java:290-345, the reverse deps the error had at its commit). Before step
/// A-4b the call ended with `Interrupted`, the parent was abandoned and bubbling stopped at the
/// root in error.
#[test]
fn a_parent_whose_future_completed_after_the_abort_is_a_candidate_of_error_bubbling() {
    let future = SettableFuture::create();
    let registered = Arc::new(CountDownLatch::new(1));
    let reached = within_a_minute(move || {
        let (future_for_parent, registered_for_parent, registered_for_error) =
            (future.clone(), registered.clone(), registered.clone());
        let ev = EvaluatorBuilder::new()
            .typed_function::<WakeParent, _>(move |_, env| {
                let _lookup = env.lookup_deferring(&[SkyKey::new(WakeError(1))])?;
                registered_for_parent.count_down();
                env.depend_on_future(future_for_parent.clone())?;
                env.complete_deferred()?;
                if env.values_missing() {
                    return Ok(None);
                }
                Ok(Some("parent".to_owned()))
            })
            .typed_function::<WakeError, _>(move |_, _| {
                registered_for_error
                    .await_()
                    .expect("the parent counts down");
                // The parent is in its wait by then.
                std::thread::sleep(Duration::from_millis(200));
                Err(SkyFunctionException::persistent(WakeFailure).into())
            })
            .build();
        {
            let future = future.clone();
            ev.graph.listeners_for_testing.inject(Arc::new(
                move |key: &SkyKey, event_type: EventType, order: Order, _: &ListenerContext| {
                    if *key == SkyKey::new(WakeError(1))
                        && event_type == EventType::SetValue
                        && order == Order::After
                    {
                        future.set();
                    }
                },
            ));
        }
        let r = eval(
            &ev,
            false,
            4,
            &[SkyKey::new(WakeParent(1)), SkyKey::new(WakeError(1))],
        );
        assert!(r.has_error(), "{r:?}");
        r.get_error(&SkyKey::new(WakeParent(1)))
            .is_some_and(|e| e.exception_as::<WakeFailure>().is_some())
    });
    assert!(reached, "error bubbling did not reach the parent");
}
