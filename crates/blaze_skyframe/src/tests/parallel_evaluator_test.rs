//! Ports of `ParallelEvaluatorTest` methods (the ones not already in `tests.rs`).
//!
//! PORT: where a Java test counts two runs of a function in a keep_going evaluation (the run that
//! returns null and the restart), the function runs once here: dependency requests block. Where
//! Java counts the normal run and the error-bubbling run, so does this port.

use super::*;
use blaze_events::{ExtendedEventHandler, Postable};
use std::panic::{AssertUnwindSafe, catch_unwind};

fn ctx_p(
    handler: Arc<StoredEventHandler>,
    keep_going: bool,
    parallelism: usize,
) -> EvaluationContext {
    EvaluationContext {
        event_handler: handler,
        ..ctx(keep_going, parallelism)
    }
}

fn catastrophic(msg: &str, transience: Transience) -> ComputeError {
    SkyFunctionException::catastrophic(SomeErrorException(msg.into()), transience).into()
}

// Java: ParallelEvaluatorTest.smoke
#[test]
fn smoke() {
    for_each_mode(
        |t| {
            t.set("a", "a")
                .set("b", "b")
                .add_dependency("ab", "a")
                .add_dependency("ab", "b");
        },
        |ev, p| {
            let events = Arc::new(StoredEventHandler::new());
            let r = ev
                .evaluate(&[k("ab")], &ctx_p(events.clone(), false, p))
                .unwrap();
            assert_eq!(*r.get(&T("ab")).unwrap(), "ab");
            assert!(events.get_events().is_empty());
            assert!(events.get_posts().is_empty());
        },
    );
}

/// Java: ParallelEvaluatorTest.runInterruptionTest. `Thread.interrupt()` of the thread that calls
/// `eval` is `Evaluator::interrupt`.
fn run_interruption_test(
    builder: impl Fn(&Latch, &T, &mut Environment<'_>) -> ComputeResultT + Send + Sync + 'static,
) {
    let thread_started = Latch::new(1);
    let started = thread_started.clone();
    let tester = new_tester();
    tester.with("a", |_| {});
    let builder = Arc::new(builder);
    let ev = EvaluatorBuilder::new()
        .function(
            T::FUNCTION,
            move |key: &SkyKey, env: &mut Environment<'_>| {
                let t = key.downcast::<T>().expect("T");
                Ok(builder(&started, t, env)?.map(|v| Arc::new(v) as SkyValue))
            },
        )
        .build();
    std::thread::scope(|scope| {
        let t = scope.spawn(|| ev.evaluate(&[k("a")], &ctx(false, 2)));
        // Start the thread and wait for a semaphore. This ensures that the thread was really
        // started.
        thread_started.wait("evaluation did not start");
        // Interrupt the thread. The evaluation must acknowledge the interruption.
        ev.interrupt();
        let r = t.join().expect("no crash");
        assert!(
            matches!(r, Err(Interrupted)),
            "evaluation should have been interrupted"
        );
    });
}

// Java: ParallelEvaluatorTest.interruptedFunction
#[test]
fn interrupted_function() {
    run_interruption_test(|thread_started, _, env| {
        // Signal the waiting test thread that the evaluator thread has really started.
        thread_started.count_down();
        // Simulate a SkyFunction that runs for 10 seconds. The main thread should interrupt it
        // shortly after it got started.
        let _ = env;
        java_sleep(Duration::from_secs(10))?;
        panic!("SkyFunction should have been interrupted");
    });
}

/// Java: `Thread.sleep(duration)`: throws `InterruptedException` (and clears the status) when
/// the thread is interrupted.
fn java_sleep(duration: Duration) -> Result<(), Interrupted> {
    let deadline = std::time::Instant::now() + duration;
    while std::time::Instant::now() < deadline {
        if blaze_shell::thread_interrupt::interrupted() {
            return Err(Interrupted);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    Ok(())
}

/// An evaluator whose `T` function runs `builder`.
fn evaluator_with(
    builder: impl Fn(&T, &mut Environment<'_>) -> ComputeResultT + Send + Sync + 'static,
) -> Evaluator {
    EvaluatorBuilder::new()
        .function(
            T::FUNCTION,
            move |key: &SkyKey, env: &mut Environment<'_>| {
                let t = key.downcast::<T>().expect("T");
                Ok(builder(t, env)?.map(|v| Arc::new(v) as SkyValue))
            },
        )
        .build()
}

// PORT: Blaze only. Java: AbstractQueueVisitor.awaitTermination(interruptWorkers = true) after a
// fail-fast error: the threads still running functions are interrupted, so blocking work (a spawn
// waiting for its child) stops instead of running to its end.
#[test]
fn in_flight_function_is_interrupted_when_another_fails_fast() {
    let slow_started = Latch::new(1);
    let started = slow_started.clone();
    let slow_was_interrupted = Arc::new(AtomicBool::new(false));
    let was_interrupted = slow_was_interrupted.clone();
    let ev = evaluator_with(move |t, _env| match t.0 {
        "slow" => {
            started.count_down();
            if java_sleep(Duration::from_secs(30)).is_err() {
                was_interrupted.store(true, Ordering::SeqCst);
                return Err(Interrupted.into());
            }
            Ok(Some("slow".into()))
        }
        _ => {
            started.wait("slow did not start");
            Err(SkyFunctionException::persistent(SomeErrorException("bad".into())).into())
        }
    });
    let begin = std::time::Instant::now();
    let r = ev.evaluate(&[k("slow"), k("bad")], &ctx(false, 2)).unwrap();
    assert!(begin.elapsed() < Duration::from_secs(20));
    assert!(slow_was_interrupted.load(Ordering::SeqCst));
    assert!(r.has_error());
    assert_eq!(exception_message(r.get_error(&k("bad")).unwrap()), "bad");
    assert!(r.get(&T("slow")).is_none());
}

// PORT: Blaze only. With keep_going an ordinary error stops nothing.
#[test]
fn in_flight_function_is_not_interrupted_by_an_error_with_keep_going() {
    let ev = evaluator_with(move |t, _env| match t.0 {
        "slow" => {
            java_sleep(Duration::from_millis(300))?;
            Ok(Some("slow".into()))
        }
        _ => Err(SkyFunctionException::persistent(SomeErrorException("bad".into())).into()),
    });
    let r = ev.evaluate(&[k("slow"), k("bad")], &ctx(true, 2)).unwrap();
    assert_eq!(*r.get(&T("slow")).unwrap(), "slow");
    assert!(r.get_error(&k("bad")).is_some());
}

// PORT: Blaze only. The interrupt flag a signal handler sets (`Evaluator::interrupt_flag`) is
// noticed by the evaluating thread, which interrupts the running functions.
#[test]
fn setting_the_interrupt_flag_interrupts_in_flight_functions() {
    let slow_started = Latch::new(1);
    let started = slow_started.clone();
    let ev = evaluator_with(move |_, _env| {
        started.count_down();
        java_sleep(Duration::from_secs(30))?;
        Ok(Some("slow".into()))
    });
    std::thread::scope(|scope| {
        let begin = std::time::Instant::now();
        let t = scope.spawn(|| ev.evaluate(&[k("slow")], &ctx(false, 2)));
        slow_started.wait("evaluation did not start");
        ev.interrupt_flag().store(true, Ordering::SeqCst);
        assert!(matches!(t.join().unwrap(), Err(Interrupted)));
        assert!(begin.elapsed() < Duration::from_secs(20));
    });
}

// PORT: Blaze only. A function that computes a dependency inline is one job per function on
// the same thread; the job of the outer function stays registered (and is interrupted) while
// the inner one ran.
#[test]
fn a_function_waiting_on_an_inline_dependency_is_still_interrupted() {
    let leaf_done = Latch::new(1);
    let done = leaf_done.clone();
    let ev = evaluator_with(move |t, env| match t.0 {
        "parent" => {
            let Some(v) = env.get_value(T("leaf"))? else {
                return Ok(None);
            };
            done.count_down();
            java_sleep(Duration::from_secs(30))?;
            Ok(Some(format!("parent of {v}")))
        }
        _ => Ok(Some("leaf".into())),
    });
    std::thread::scope(|scope| {
        let begin = std::time::Instant::now();
        let t = scope.spawn(|| ev.evaluate(&[k("parent")], &ctx(false, 1)));
        leaf_done.wait("parent did not resume");
        ev.interrupt();
        assert!(matches!(t.join().unwrap(), Err(Interrupted)));
        assert!(begin.elapsed() < Duration::from_secs(20));
    });
}

// Java: ParallelEvaluatorTest.interruptedEvaluatorThread
#[test]
fn interrupted_evaluator_thread() {
    let value_id_counter = AtomicUsize::new(0);
    run_interruption_test(move |thread_started, _, env| {
        // Signal the waiting test thread that the Evaluator thread has really started.
        thread_started.count_down();
        // Keep the evaluator busy until the test's thread gets scheduled and can interrupt the
        // Evaluator's thread.
        std::thread::sleep(Duration::from_millis(1));
        let n = value_id_counter.fetch_add(1, Ordering::SeqCst);
        env.get_value(T(leak(format!("a{n}"))))?;
        // This method never throws InterruptedException itself, therefore it's the responsibility
        // of the Evaluator to detect the interrupt and avoid calling subsequent SkyFunctions.
        Ok(None)
    });
}

// Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:419 ParallelEvaluatorTest.interruptedEvaluatorThreadAfterEnqueueBeforeWaitForCompletionAndConstructResult
// PORT: Java spies (Mockito) on B's entry and makes `addReverseDepAndCheckIfDone(null)` wait
// and then throw the InterruptedException it sees; here the graph listener (`graph_listener`,
// the test hook at that call) waits, sees the interrupt of the evaluating thread (the
// evaluator's interrupt flag) and returns, and the evaluation of B then stops on the interrupt.
#[test]
fn interrupted_evaluator_thread_after_enqueue_before_wait_for_completion_and_construct_result() {
    use crate::graph_listener::{Context as ListenerContext, EventType, Order};
    // This is a regression test for a crash bug in
    // AbstractExceptionalParallelEvaluator#doMutatingEvaluation in a very specific window of time
    // between enqueueing one top-level node for evaluation and checking if another top-level
    // node is done.

    // When we have two top-level nodes, A and B,
    let key_a = k("a");
    let key_b = k("b");

    // And rig the graph and node entries, such that B's addReverseDepAndCheckIfDone waits for A
    // to start computing and then tries to observe an interrupt (which will happen on the
    // calling thread, aka the main Skyframe evaluation thread),
    let key_a_started_computing_latch = Latch::new(1);
    let key_b_add_reverse_dep_and_check_if_done_latch = Latch::new(1);
    let key_b_add_reverse_dep_and_check_if_done_interrupted = Arc::new(AtomicBool::new(false));
    let key_a_compute_interrupted = Arc::new(AtomicBool::new(false));
    let tester = new_tester();
    // And A's SkyFunction tries to observe an interrupt after it starts computing,
    {
        let (started, interrupted) = (
            key_a_started_computing_latch.clone(),
            key_a_compute_interrupted.clone(),
        );
        tester.set_builder("a", move |_, _| {
            started.count_down();
            match java_sleep(Duration::from_secs(60)) {
                Err(e) => {
                    interrupted.store(true, Ordering::SeqCst);
                    Err(e.into())
                }
                Ok(()) => panic!("IllegalStateException: shouldn't get here"),
            }
        });
    }
    let ev = tester_evaluator(tester);
    {
        let key_b = key_b.clone();
        let (a_started, b_latch, b_interrupted) = (
            key_a_started_computing_latch.clone(),
            key_b_add_reverse_dep_and_check_if_done_latch.clone(),
            key_b_add_reverse_dep_and_check_if_done_interrupted.clone(),
        );
        // Java: Thread.sleep in the main evaluation thread, interrupted by evalThread.interrupt().
        let main_thread_interrupt = ev.interrupt_flag();
        ev.graph.listeners_for_testing.inject(Arc::new(
            move |key: &SkyKey, event_type: EventType, order: Order, context: &ListenerContext| {
                if *key == key_b
                    && event_type == EventType::AddReverseDep
                    && order == Order::Before
                    && matches!(context, ListenerContext::Null)
                {
                    a_started.wait("A did not start computing");
                    b_latch.count_down();
                    let deadline = std::time::Instant::now() + Duration::from_secs(60);
                    while std::time::Instant::now() < deadline {
                        if main_thread_interrupt.load(Ordering::SeqCst) {
                            b_interrupted.store(true, Ordering::SeqCst);
                            return;
                        }
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    panic!("IllegalStateException: shouldn't get here");
                }
            },
        ));
    }

    // And we have a dedicated thread that kicks off the evaluation of A and B together (in that
    // order).
    std::thread::scope(|scope| {
        let eval_thread = scope.spawn(|| ev.evaluate(&[key_a, key_b], &ctx(true, 8)));
        // Then when we start that thread, we (the thread running the test) are able to observe
        // that B's addReverseDepAndCheckIfDone has just been called (implying that A has started
        // to be computed).
        key_b_add_reverse_dep_and_check_if_done_latch.wait("B's addReverseDepAndCheckIfDone");
        // Then when we interrupt the evaluation thread,
        ev.interrupt();
        // The evaluation thread eventually terminates.
        let r = eval_thread.join().expect("no crash");
        assert!(matches!(r, Err(Interrupted)), "{r:?}");
    });
    // And we are able to verify both that A's SkyFunction had observed an interrupt,
    assert!(key_a_compute_interrupted.load(Ordering::SeqCst));
    // And also that B's addReverseDepAndCheckIfDoneInterrupted had observed an interrupt.
    assert!(key_b_add_reverse_dep_and_check_if_done_interrupted.load(Ordering::SeqCst));
}

// Java: ParallelEvaluatorTest.unrecoverableError
#[test]
fn unrecoverable_error() {
    let ev = EvaluatorBuilder::new()
        .function(
            T::FUNCTION,
            |_: &SkyKey, _: &mut Environment<'_>| -> ComputeResult {
                panic!("CustomRuntimeException")
            },
        )
        .build();
    let re = catch_unwind(AssertUnwindSafe(|| ev.evaluate(&[k("a")], &ctx(false, 2))))
        .expect_err("RuntimeException");
    let message = re.downcast_ref::<String>().expect("message");
    assert!(
        message.contains("Unrecoverable error while evaluating node 'a'"),
        "{message}"
    );
    // Java: hasCauseThat().isInstanceOf(CustomRuntimeException.class)
    assert!(
        message.ends_with("\nCaused by: CustomRuntimeException"),
        "{message}"
    );
}

/// Java: ParallelEvaluatorTest.ExamplePost
#[derive(Debug)]
struct ExamplePost {
    store_for_replay: bool,
}
impl Postable for ExamplePost {
    fn store_for_replay(&self) -> bool {
        self.store_for_replay
    }
}

/// Java: ParallelEvaluatorTest.SkyframeEventType
#[derive(Clone, Copy, Debug, PartialEq)]
enum SkyframeEventType {
    Event,
    Post,
}

#[derive(Clone)]
enum TestReportable {
    Event(Event),
    Post(Arc<dyn Postable>),
}

impl TestReportable {
    fn report_to(&self, handler: &dyn ExtendedEventHandler) {
        match self {
            TestReportable::Event(e) => handler.handle(e),
            TestReportable::Post(p) => handler.post(p.clone()),
        }
    }
    /// `withTag`: posts have no tag.
    fn with_tag(&self, tag: &str) -> TestReportable {
        match self {
            TestReportable::Event(e) => TestReportable::Event(e.with_tag(Some(tag))),
            TestReportable::Post(p) => TestReportable::Post(p.clone()),
        }
    }
}

impl SkyframeEventType {
    fn create_unstored(self) -> TestReportable {
        match self {
            SkyframeEventType::Event => TestReportable::Event(Event::progress("analyzing")),
            SkyframeEventType::Post => TestReportable::Post(Arc::new(ExamplePost {
                store_for_replay: false,
            })),
        }
    }
    fn create_stored(self) -> TestReportable {
        match self {
            SkyframeEventType::Event => TestReportable::Event(Event::error("broken")),
            SkyframeEventType::Post => TestReportable::Post(Arc::new(ExamplePost {
                store_for_replay: true,
            })),
        }
    }
    /// `assertThat(eventType.getResults(reportedEvents)).containsExactly(expected...)`.
    fn assert_results(self, reported: &StoredEventHandler, expected: &[&TestReportable]) {
        match self {
            SkyframeEventType::Event => {
                let want: Vec<Event> = expected
                    .iter()
                    .map(|r| match r {
                        TestReportable::Event(e) => e.clone(),
                        TestReportable::Post(_) => unreachable!(),
                    })
                    .collect();
                assert_eq!(reported.get_events(), want);
            }
            SkyframeEventType::Post => {
                let got = reported.get_posts();
                assert_eq!(got.len(), expected.len(), "{got:?}");
                for (g, w) in got.iter().zip(expected) {
                    match w {
                        TestReportable::Post(p) => assert!(Arc::ptr_eq(g, p)),
                        TestReportable::Event(_) => unreachable!(),
                    }
                }
            }
        }
    }
}

// Java: ParallelEvaluatorTest.noEventStorage_unstoredEvent_reportedImmediately_notReplayed
#[test]
fn no_event_storage_unstored_event_reported_immediately_not_replayed() {
    for event_type in [SkyframeEventType::Event, SkyframeEventType::Post] {
        let reported_events = Arc::new(StoredEventHandler::new());
        let evaluated = Arc::new(AtomicBool::new(false));
        let unstored_event = event_type.create_unstored();
        let tester = new_tester();
        {
            let (evaluated, unstored_event, reported_events) = (
                evaluated.clone(),
                unstored_event.clone(),
                reported_events.clone(),
            );
            tester.set_builder("key", move |_, env| {
                evaluated.store(true, Ordering::SeqCst);
                unstored_event.report_to(env.listener());
                event_type.assert_results(&reported_events, &[&unstored_event]);
                Ok(Some("value".into()))
            });
        }
        let ev = tester_evaluator(tester);
        ev.evaluate(&[k("key")], &ctx_p(reported_events.clone(), false, 2))
            .unwrap();
        assert!(evaluated.load(Ordering::SeqCst));
        event_type.assert_results(&reported_events, &[&unstored_event]);

        reported_events.clear();
        evaluated.store(false, Ordering::SeqCst);
        ev.evaluate(&[k("key")], &ctx_p(reported_events.clone(), false, 2))
            .unwrap();
        assert!(!evaluated.load(Ordering::SeqCst));
        event_type.assert_results(&reported_events, &[]);
    }
}

// Java: ParallelEvaluatorTest.noEventStorage_storedEvent_reportedAfterSkyFunctionCompletes_notReplayed
#[test]
fn no_event_storage_stored_event_reported_after_sky_function_completes_not_replayed() {
    for event_type in [SkyframeEventType::Event, SkyframeEventType::Post] {
        let reported_events = Arc::new(StoredEventHandler::new());
        let tag = "this is the tag";
        let evaluated_mid = Arc::new(AtomicBool::new(false));
        let stored_event = event_type.create_stored();
        let tagged_event = stored_event.with_tag(tag);
        let tester = new_tester();
        {
            let (tagged_event, reported_events) = (tagged_event.clone(), reported_events.clone());
            tester.set_builder("top", move |_, env| {
                if env.get_value(T("mid"))?.is_none() {
                    return Ok(None);
                }
                event_type.assert_results(&reported_events, &[&tagged_event]);
                Ok(Some("topValue".into()))
            });
        }
        {
            let (evaluated_mid, stored_event, reported_events) = (
                evaluated_mid.clone(),
                stored_event.clone(),
                reported_events.clone(),
            );
            tester
                .set_builder("mid", move |_, env| {
                    evaluated_mid.store(true, Ordering::SeqCst);
                    stored_event.report_to(env.listener());
                    event_type.assert_results(&reported_events, &[]);
                    if env.get_value(T("bottom"))?.is_none() {
                        return Ok(None);
                    }
                    Ok(Some("midValue".into()))
                })
                .with("mid", |s| s.tag = Some(tag.to_string()))
                .set("bottom", "depValue");
        }
        let ev = EvaluatorBuilder::new()
            .client(tester.clone())
            .function(T::FUNCTION, TaggingTestFunction(tester))
            .build();
        ev.evaluate(&[k("top")], &ctx_p(reported_events.clone(), false, 2))
            .unwrap();
        assert!(evaluated_mid.load(Ordering::SeqCst));
        event_type.assert_results(&reported_events, &[&tagged_event]);

        reported_events.clear();
        evaluated_mid.store(false, Ordering::SeqCst);
        ev.evaluate(&[k("top")], &ctx_p(reported_events.clone(), false, 2))
            .unwrap();
        assert!(!evaluated_mid.load(Ordering::SeqCst));
        event_type.assert_results(&reported_events, &[]);
    }
}

// Java: ParallelEvaluatorTest.shouldCreateErrorValueWithRootCause
#[test]
fn should_create_error_value_with_root_cause() {
    for_each_mode(
        |t| {
            t.set("a", "a")
                .add_dependency("parent", "a")
                .add_dependency("parent", "error")
                .set_has_error("error", true);
        },
        |ev, _| {
            eval_value_in_error(ev, &k("parent"));
        },
    );
}

// Java: ParallelEvaluatorTest.shouldBuildOneTarget
#[test]
fn should_build_one_target() {
    for_each_mode(
        |t| {
            t.set("a", "a")
                .set("b", "b")
                .add_dependency("parent", "error")
                .add_dependency("parent", "a")
                .set_has_error("error", true)
                .add_dependency("ab", "a")
                .add_dependency("ab", "b");
        },
        |ev, p| {
            let r = eval(ev, true, p, &[k("parent"), k("ab")]);
            assert!(r.get_error(&k("parent")).is_some());
            assert_eq!(*r.get(&T("ab")).unwrap(), "ab");
        },
    );
}

// Java: ParallelEvaluatorTest.incrementalCycleWithCatastropheAndFailedBubbleUp
#[test]
fn incremental_cycle_with_catastrophe_and_failed_bubble_up() {
    for p in [1, 4] {
        let tester = new_tester();
        tester
            .set_builder("top", |_, env| {
                env.get_value(T("cycle"))?;
                Ok(if env.values_missing() {
                    None
                } else {
                    Some("top".into())
                })
            })
            .set_builder("cycle", |_, env| {
                env.get_values_and_exceptions(&[k("cycle"), k("catastrophe")])?;
                assert!(env.values_missing());
                Ok(None)
            })
            .set_builder("catastrophe", |_, _| {
                Err(catastrophic("catastrophe", Transience::Transient))
            });
        let ev = tester_evaluator(tester);
        // Java: DeterministicHelper.DeterministicProcessableGraph. "cycle" comes alphabetically
        // before "top", so bubbling goes from "cycle" into "cycle" again.
        ev.deterministic_for_testing.store(true, Ordering::SeqCst);
        let r = eval(&ev, true, p, &[k("top")]);
        assert!(r.has_error());
        assert_eq!(
            r.get_error(&k("top")).unwrap().get_cycle_info(),
            &[CycleInfo::create_cycle_info(
                vec![k("top")],
                vec![k("cycle")]
            )]
        );
    }
}

// Java: ParallelEvaluatorTest.parentFailureDoesntAffectChild
#[test]
fn parent_failure_doesnt_affect_child() {
    for_each_mode(
        |t| {
            t.set_has_error("parent", true)
                .set("child", "onions")
                .add_dependency("parent", "child");
        },
        |ev, p| {
            let r = eval(ev, true, p, &[k("parent"), k("child")]);
            // Child is guaranteed to complete successfully before parent can run (and fail),
            // since parent depends on it.
            assert_eq!(*r.get(&T("child")).unwrap(), "onions");
            assert!(r.get_error(&k("parent")).is_some());
        },
    );
}

// Java: ParallelEvaluatorTest.newParentOfErrorShouldHaveError
#[test]
fn new_parent_of_error_should_have_error() {
    for_each_mode(
        |t| {
            t.set_has_error("error", true)
                .add_dependency("parent", "error");
        },
        |ev, _| {
            eval_value_in_error(ev, &k("error"));
            eval_value_in_error(ev, &k("parent"));
        },
    );
}

// Java: ParallelEvaluatorTest.errorTwoLevelsDeep
#[test]
fn error_two_levels_deep() {
    for_each_mode(
        |t| {
            t.set_has_error("error", true)
                .add_dependency("mid", "error")
                .add_dependency("parent", "mid");
        },
        |ev, _| {
            eval_value_in_error(ev, &k("parent"));
        },
    );
}

// Java: ParallelEvaluatorTest.valueNotUsedInFailFastErrorRecovery
#[test]
fn value_not_used_in_fail_fast_error_recovery() {
    for_each_mode(
        |t| {
            t.add_dependency("top", "midRecovery")
                .add_error_dependency("midRecovery", "bad", "i recovered")
                .set_has_error("bad", true);
        },
        |ev, p| {
            let r = eval(ev, true, p, &[k("midRecovery")]);
            assert!(r.error_map().is_empty());
            assert!(!r.has_error());
            assert_eq!(*r.get(&T("midRecovery")).unwrap(), "i recovered");

            let r = eval(ev, false, p, &[k("top")]);
            assert!(r.has_error());
            assert!(r.key_names().is_empty());
            assert_eq!(r.error_map().len(), 1);
            assert!(r.get_error(&k("top")).unwrap().get_exception().is_some());
        },
    );
}

// Java: ParallelEvaluatorTest.multipleRootCauses
#[test]
fn multiple_root_causes() {
    for_each_mode(
        |t| {
            t.set_has_error("error", true)
                .set_has_error("error2", true)
                .set_has_error("error3", true)
                .add_dependency("mid", "error")
                .add_dependency("mid", "error2")
                .add_dependency("parent", "mid")
                .add_dependency("parent", "error2")
                .add_dependency("parent", "error3");
        },
        |ev, _| {
            eval_value_in_error(ev, &k("parent"));
        },
    );
}

// Java: ParallelEvaluatorTest.rootCauseWithNoKeepGoing
#[test]
fn root_cause_with_no_keep_going() {
    for_each_mode(
        |t| {
            t.set_has_error("error", true)
                .add_dependency("mid", "error")
                .add_dependency("parent", "mid");
        },
        |ev, p| {
            let r = eval(ev, false, p, &[k("parent")]);
            singleton_error(&r, &k("parent"));
        },
    );
}

// Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:1286 ParallelEvaluatorTest.errorBubblesToParentsOfTopLevelValue
#[test]
fn error_bubbles_to_parents_of_top_level_value() {
    use crate::graph_listener::{Context as ListenerContext, EventType, Order};
    for _ in 0..20 {
        let parent_key = k("parent");
        let error_key = k("error");
        let latch = Latch::new(1);
        let tester = new_tester();
        tester.set_chained(
            "error",
            Chained {
                wait_to_finish: Some(latch.clone()),
                ..Chained::default()
            },
        );
        tester.add_dependency("parent", "error");
        let ev = tester_evaluator(tester);
        {
            let (parent_key, error_key) = (parent_key.clone(), error_key.clone());
            ev.graph.listeners_for_testing.inject(Arc::new(
                move |key: &SkyKey,
                      event_type: EventType,
                      order: Order,
                      context: &ListenerContext| {
                    if *key == error_key
                        && context.key() == Some(&parent_key)
                        && event_type == EventType::AddReverseDep
                        && order == Order::After
                    {
                        latch.count_down();
                    }
                },
            ));
        }
        let r = eval(&ev, false, 8, &[parent_key, error_key]);
        assert_eq!(r.error_map().len(), 2, "{r:?}");
    }
}

// Java: ParallelEvaluatorTest.manyUnprocessedValuesInCycle
#[test]
fn many_unprocessed_values_in_cycle() {
    let (last_self, first_self, mid_self) = ("zlastSelf", "afirstSelf", "midSelf9");
    for_each_mode(
        |t| {
            // We add firstSelf first so that it is processed last in cycle detection (LIFO),
            // meaning that none of the dep values have to be cleared from firstSelf.
            t.add_dependency(first_self, first_self);
            for i in 0..100 {
                let first_dep = leak(format!("first{i}"));
                let mid_dep = leak(format!("midSelf{i}dep"));
                let last_dep = leak(format!("last{i}"));
                t.add_dependency(first_self, first_dep)
                    .add_dependency(mid_self, mid_dep)
                    .add_dependency(last_self, last_dep);
                if i == 90 {
                    // Most of the deps will be cleared from midSelf.
                    t.add_dependency(mid_self, mid_self);
                }
                t.add_dependency(first_dep, first_dep)
                    .add_dependency(mid_dep, mid_dep)
                    .add_dependency(last_dep, last_dep);
            }
            // All the deps will be cleared from lastSelf.
            t.add_dependency(last_self, last_self);
        },
        |ev, p| {
            let r = eval(ev, true, p, &[k(last_self), k(first_self), k(mid_self)]);
            assert!(r.key_names().is_empty(), "{r:?}");
            let keys: HashSet<SkyKey> = r.error_map().iter().map(|(key, _)| key.clone()).collect();
            assert_eq!(
                keys,
                HashSet::from([k(last_self), k(first_self), k(mid_self)])
            );

            // Check lastSelfKey.
            let cycle_info = only_cycle(&r, &k(last_self));
            assert_eq!(cycle_info.get_cycle(), &[k(last_self)]);
            assert!(cycle_info.get_path_to_cycle().is_empty());

            // Check firstSelfKey. It should not have discovered its own self-edge, because there
            // were too many other values before it in the queue.
            assert_many_cycles(r.get_error(&k(first_self)).unwrap(), &k(first_self), false);

            // Check midSelfKey. It should have discovered its own self-edge.
            assert_many_cycles(r.get_error(&k(mid_self)).unwrap(), &k(mid_self), true);
        },
    );
}

/// Checks that errorInfo has many self-edge cycles, and that one of them is a self-edge of
/// topKey, if `self_edge` is true.
// Java: ParallelEvaluatorTest.assertManyCycles
fn assert_many_cycles(error_info: &ErrorInfo, top_key: &SkyKey, self_edge: bool) {
    assert!(error_info.get_cycle_info().len() > 1);
    assert!(error_info.get_cycle_info().len() < 50);
    let mut found_self_edge = false;
    for cycle in error_info.get_cycle_info() {
        assert_eq!(cycle.get_cycle().len(), 1); // Self-edge.
        if !cycle.get_path_to_cycle().is_empty() {
            assert_eq!(cycle.get_path_to_cycle(), std::slice::from_ref(top_key));
        } else {
            assert_eq!(cycle.get_cycle(), std::slice::from_ref(top_key));
            found_self_edge = true;
        }
    }
    assert_eq!(found_self_edge, self_edge, "{error_info:?}, {top_key:?}");
}

// Java: ParallelEvaluatorTest.errorValueStoredWithKeepGoing
#[test]
fn error_value_stored_with_keep_going() {
    let tester = new_tester();
    tester.set_has_error("my_error_value", true);
    let ev = tester_evaluator(tester.clone());
    let r = eval(&ev, true, 2, &[k("my_error_value")]);
    singleton_error(&r, &k("my_error_value"));
    // Update value. But builder won't rebuild it.
    tester
        .set_has_error("my_error_value", false)
        .set("my_error_value", "no error?");
    let r = eval(&ev, true, 2, &[k("my_error_value")]);
    singleton_error(&r, &k("my_error_value"));
}

// Java: ParallelEvaluatorTest.continueWithErrorDep
#[test]
fn continue_with_error_dep() {
    for_each_mode(
        |t| {
            t.set_has_error("my_error_value", true)
                .set("after", "after")
                .add_error_dependency("parent", "my_error_value", "recovered")
                .add_dependency("parent", "after");
        },
        |ev, p| {
            let r = eval(ev, true, p, &[k("parent")]);
            assert!(r.error_map().is_empty());
            assert_eq!(*r.get(&T("parent")).unwrap(), "recoveredafter");
            let r = eval(ev, false, p, &[k("parent")]);
            singleton_error(&r, &k("parent"));
        },
    );
}

// Java: ParallelEvaluatorTest.transformErrorDep
#[test]
fn transform_error_dep() {
    for keep_going in [false, true] {
        for_each_mode(
            |t| {
                t.set_has_error("my_error_value", true)
                    .add_error_dependency("parent", "my_error_value", "recovered")
                    .set_has_error("parent", true);
            },
            |ev, p| {
                let r = eval(ev, keep_going, p, &[k("parent")]);
                let error = singleton_error(&r, &k("parent"));
                // The parent recovered from the child's error and threw its own (in error
                // bubbling without keep_going).
                assert_eq!(exception_message(error), "parent");
            },
        );
    }
}

// Java: ParallelEvaluatorTest.transformErrorDepOneLevelDownKeepGoing
#[test]
fn transform_error_dep_one_level_down_keep_going() {
    for_each_mode(
        |t| {
            t.set_has_error("my_error_value", true)
                .set("after", "after")
                .add_error_dependency("parent", "my_error_value", "recovered")
                .set("parent", "parent value")
                .add_dependency("top", "parent")
                .add_dependency("top", "after");
        },
        |ev, p| {
            let r = eval(ev, true, p, &[k("top")]);
            assert_eq!(r.key_names(), vec![k("top")]);
            assert_eq!(*r.get(&T("top")).unwrap(), "parent valueafter");
            assert!(r.error_map().is_empty());
        },
    );
}

// Java: ParallelEvaluatorTest.transformErrorDepOneLevelDownNoKeepGoing
#[test]
fn transform_error_dep_one_level_down_no_keep_going() {
    for_each_mode(
        |t| {
            t.set_has_error("my_error_value", true)
                .set("after", "after")
                .add_error_dependency("parent", "my_error_value", "recovered")
                .set("parent", "parent value")
                .add_dependency("top", "parent")
                .add_dependency("top", "after");
        },
        |ev, p| {
            let r = eval(ev, false, p, &[k("top")]);
            singleton_error(&r, &k("top"));
        },
    );
}

// Java: ParallelEvaluatorTest.errorDepDoesntStopOtherDep
#[test]
fn error_dep_doesnt_stop_other_dep() {
    let tester = new_tester();
    tester.set_has_error("error", true);
    let ev = tester_evaluator(tester.clone());
    let r1 = eval(&ev, true, 2, &[k("error")]);
    assert!(r1.has_error());
    assert!(r1.get_error(&k("error")).unwrap().get_exception().is_some());
    tester.set("other", "other");
    let top_exception: SkyError = Arc::new(SomeErrorException("top exception".into()));
    let num_computes = Arc::new(AtomicUsize::new(0));
    {
        let (top_exception, num_computes) = (top_exception.clone(), num_computes.clone());
        tester.set_builder("top", move |_, env| {
            let values = env.get_values_and_exceptions(&[k("error"), k("other")])?;
            // PORT: Java's first run finds "other" not done (valuesMissing) and the restart
            // finds everything done. The one run here is that restart.
            assert_eq!(num_computes.fetch_add(1, Ordering::SeqCst), 0);
            assert!(!env.values_missing());
            match values.get_or_throw::<SomeErrorException>(&k("error")) {
                Ok(_) => panic!("Should have thrown"),
                Err(_) => Err(SkyFunctionException::from_cause(
                    top_exception.clone(),
                    Transience::Persistent,
                )
                .into()),
            }
        });
    }
    let r2 = eval(&ev, true, 2, &[k("top")]);
    assert!(r2.has_error());
    assert!(Arc::ptr_eq(
        r2.get_error(&k("top")).unwrap().get_exception().unwrap(),
        &top_exception
    ));
    assert_eq!(num_computes.load(Ordering::SeqCst), 1);
}

// Java: ParallelEvaluatorTest.cycleWithMultipleUnfinishedChildren
// PORT: the isCycleNodePartialReevaluation=true variant is not ported (partial reevaluation).
#[test]
fn cycle_with_multiple_unfinished_children() {
    for_each_mode(
        |t| {
            t.add_dependency("top", "mid")
                // selfEdge* come before cycleKey, so cycleKey's path will be checked first
                // (LIFO), and the cycle with mid will be detected before the selfEdge* cycles
                // are.
                .add_dependency("mid", "selfEdge1")
                .add_dependency("mid", "selfEdge2")
                .add_dependency("mid", "cycle")
                .add_dependency("cycle", "mid")
                .add_dependency("selfEdge1", "selfEdge1")
                .add_dependency("selfEdge2", "selfEdge2");
        },
        |ev, p| {
            let r = eval(ev, true, p, &[k("top")]);
            let cycle_info = only_cycle(&r, &k("top"));
            assert_eq!(r.error_map().len(), 1);
            assert_eq!(cycle_info.get_path_to_cycle(), &[k("top")]);
            assert_eq!(cycle_info.get_cycle(), &[k("mid"), k("cycle")]);
        },
    );
}

/// The graph of the "value in cycle depends on error" regression tests: top -> mid ->
/// {error, cycle}, cycle -> mid. "mid" asks for both deps in one batch: with one request at a
/// time "cycle" would only start after "error" has thrown (requests block), and the Java tests
/// need "cycle" to have declared its dep on "mid" before that.
fn cycle_and_error(tester: &Tester, error_waits_for: Arc<Latch>, cycle_finish: Arc<Latch>) {
    tester
        .add_dependency("top", "mid")
        .add_dependency("mid", "error")
        .add_dependency("mid", "cycle")
        .with("mid", |s| s.batch = true)
        // We need to ensure that cycle value has finished its work, and we have recorded
        // dependencies.
        .set_chained(
            "cycle",
            Chained {
                notify_finish: Some(cycle_finish),
                value: Some(""),
                deps: vec!["mid"],
                ..Chained::default()
            },
        )
        .set_chained(
            "error",
            Chained {
                wait_to_finish: Some(error_waits_for),
                ..Chained::default()
            },
        );
}

// Java: ParallelEvaluatorTest.cycleAndErrorInBubbleUp
// PORT: the isCycleNodePartialReevaluation=true variants are not ported (partial reevaluation).
#[test]
fn cycle_and_error_in_bubble_up() {
    for keep_going in [false, true] {
        for _ in 0..10 {
            let tester = new_tester();
            let cycle_finish = Latch::new(1);
            cycle_and_error(&tester, cycle_finish.clone(), cycle_finish);
            let ev = tester_evaluator(tester);
            // Java: DeterministicHelper.DeterministicProcessableGraph: "mid" bubbles up to
            // "cycle" before "top".
            ev.deterministic_for_testing.store(true, Ordering::SeqCst);
            let r = eval(&ev, keep_going, 4, &[k("top")]);
            assert_eq!(
                singleton_error(&r, &k("top")).get_cycle_info(),
                &[CycleInfo::create_cycle_info(
                    vec![k("top")],
                    vec![k("mid"), k("cycle")]
                )],
                "{r:?}"
            );
        }
    }
}

// Java: ParallelEvaluatorTest.cycleAndErrorAndOtherInBubbleUp
#[test]
fn cycle_and_error_and_other_in_bubble_up() {
    for _ in 0..10 {
        let tester = new_tester();
        let top_start_and_cycle_finish = Latch::new(2);
        cycle_and_error(
            &tester,
            // error waits until otherTop starts and cycle finishes, to make sure otherTop will
            // request its dep before the threadpool shuts down.
            top_start_and_cycle_finish.clone(),
            top_start_and_cycle_finish.clone(),
        );
        // In nokeep_going mode, otherTop will wait until the threadpool has received an
        // exception, then request its own dep. This guarantees that there is a value that is not
        // finished when cycle detection happens.
        tester.set_chained(
            "otherTop",
            Chained {
                notify_start: Some(top_start_and_cycle_finish),
                wait_to_finish: Some(Latch::new(0)),
                wait_for_exception: true,
                value: Some("never returned"),
                deps: vec!["dep that never builds"],
                ..Chained::default()
            },
        );
        let ev = tester_evaluator(tester);
        ev.deterministic_for_testing.store(true, Ordering::SeqCst);
        let r = eval(&ev, false, 4, &[k("top"), k("otherTop")]);
        assert_eq!(r.error_map().len(), 1, "{r:?}");
        let cycle_info = only_cycle(&r, &k("top"));
        assert_eq!(cycle_info.get_path_to_cycle(), &[k("top")]);
        assert_eq!(cycle_info.get_cycle(), &[k("mid"), k("cycle")]);
    }
}

// Java: ParallelEvaluatorTest.cycleAndErrorAndError
// PORT: the isCycleNodePartialReevaluation=true variants are not ported (partial reevaluation).
#[test]
fn cycle_and_error_and_error() {
    for keep_going in [false, true] {
        for _ in 0..10 {
            let tester = new_tester();
            let top_start_and_cycle_finish = Latch::new(2);
            cycle_and_error(
                &tester,
                top_start_and_cycle_finish.clone(),
                top_start_and_cycle_finish.clone(),
            );
            // In nokeep_going mode, otherTop will wait until the threadpool has received an
            // exception, then throw its own exception. This guarantees that its exception will
            // not be the one bubbling up, but that there is a top-level value with an exception
            // by the time the bubbling up starts.
            tester.set_chained(
                "otherTop",
                Chained {
                    notify_start: Some(top_start_and_cycle_finish),
                    wait_to_finish: Some(Latch::new(0)),
                    wait_for_exception: !keep_going,
                    ..Chained::default()
                },
            );
            let ev = tester_evaluator(tester);
            ev.deterministic_for_testing.store(true, Ordering::SeqCst);
            let r = eval(&ev, keep_going, 4, &[k("top"), k("otherTop")]);
            if keep_going {
                assert_eq!(r.error_map().len(), 2, "{r:?}");
            }
            assert_eq!(
                r.get_error(&k("top"))
                    .expect("top in error")
                    .get_cycle_info(),
                &[CycleInfo::create_cycle_info(
                    vec![k("top")],
                    vec![k("mid"), k("cycle")]
                )],
                "{r:?}"
            );
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct ChildKey(&'static str);
impl fmt::Debug for ChildKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "child:{}", self.0)
    }
}
impl Key for ChildKey {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("child");
    // Java: ParallelEvaluatorTest.CHILD_TYPE (createHermetic)
    const HERMETICITY: crate::FunctionHermeticity = crate::FunctionHermeticity::Hermetic;
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct ParentKey(&'static str);
impl fmt::Debug for ParentKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "parent:{}", self.0)
    }
}
impl Key for ParentKey {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("parent");
    // Java: ParallelEvaluatorTest.PARENT_TYPE (createHermetic)
    const HERMETICITY: crate::FunctionHermeticity = crate::FunctionHermeticity::Hermetic;
}

// Java: ParallelEvaluatorTest.testFunctionCrashTrace
#[test]
fn test_function_crash_trace() {
    let ev = EvaluatorBuilder::new()
        .typed_function::<ChildKey, _>(|_, _| panic!("I WANT A PONY!!!"))
        .typed_function::<ParentKey, _>(|_, env| {
            if env.get_value(ChildKey("billy the kid"))?.is_none() {
                return Ok(None);
            }
            panic!("IllegalStateException"); // Should never get here.
        })
        .build();
    let e = catch_unwind(AssertUnwindSafe(|| {
        ev.evaluate(&[SkyKey::new(ParentKey("octodad"))], &ctx(false, 2))
    }))
    .expect_err("RuntimeException");
    let message = e.downcast_ref::<String>().expect("message");
    // Java: e.getMessage(), then e.getCause().getMessage().
    assert_eq!(
        message,
        "Unrecoverable error while evaluating node 'child:billy the kid' (requested by nodes \
         'parent:octodad')\nCaused by: I WANT A PONY!!!"
    );
}

#[derive(Debug, Clone, PartialEq)]
struct SomeOtherErrorException(String);
impl fmt::Display for SomeOtherErrorException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for SomeOtherErrorException {}

// Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:2406 ParallelEvaluatorTest.declareDependenciesAndCheckIfValuesMissing
///
/// PORT: the parent runs once (Java: twice, its first run ends with the child not done and the
/// restart sees it in error); the run here is Java's second.
#[test]
fn declare_dependencies_and_check_if_values_missing() {
    let tester = new_tester();
    let num_computes = Arc::new(AtomicUsize::new(0));
    let reported = Arc::new(Mutex::new(Vec::<String>::new()));
    tester
        .set_builder("error", |_, _| {
            Err(SkyFunctionException::persistent(SomeErrorException("child error".into())).into())
        })
        .set_builder("parent", {
            let num_computes = num_computes.clone();
            let reported = reported.clone();
            move |_, env| {
                let values_missing =
                    crate::graph_traversing_helper::declare_dependencies_and_check_if_values_missing_with_reporter(
                        env,
                        &[k("error")],
                        |e| e.downcast_ref::<SomeOtherErrorException>().is_some(),
                        &|m| reported.lock().push(m.to_owned()),
                    )?;
                num_computes.fetch_add(1, Ordering::SeqCst);
                assert!(values_missing);
                Ok(None)
            }
        });
    let ev = tester_evaluator(tester);
    let r = eval(&ev, true, 2, &[k("parent")]);
    assert_eq!(
        *reported.lock(),
        vec![format!(
            "Value for: '{:?}' was missing, this should never happen",
            k("error")
        )]
    );
    assert!(r.has_error());
    assert_eq!(
        exception_message(singleton_error(&r, &k("parent"))),
        "child error"
    );
    assert_eq!(num_computes.load(Ordering::SeqCst), 1);
}

// Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:2447 ParallelEvaluatorTest.declareDependenciesAndCheckIfNotValuesMissing
///
/// PORT: as above, the parent runs once: its only run is Java's second, where the expected
/// exception counts as present (`valuesMissing` false).
#[test]
fn declare_dependencies_and_check_if_not_values_missing() {
    let tester = new_tester();
    let num_computes = Arc::new(AtomicUsize::new(0));
    tester
        .set("other", "other")
        .set_builder("error", |_, _| {
            Err(SkyFunctionException::persistent(SomeErrorException("child error".into())).into())
        })
        .set_builder("parent", {
            let num_computes = num_computes.clone();
            move |_, env| {
                num_computes.fetch_add(1, Ordering::SeqCst);
                let values_missing =
                    crate::graph_traversing_helper::declare_dependencies_and_check_if_values_missing(
                        env,
                        &[k("other"), k("error")],
                        |e| e.downcast_ref::<SomeErrorException>().is_some(),
                    )?;
                assert!(!values_missing);
                Ok(None)
            }
        });
    let ev = tester_evaluator(tester);
    let r = eval(&ev, true, 2, &[k("parent")]);
    assert!(r.has_error());
    assert_eq!(
        exception_message(singleton_error(&r, &k("parent"))),
        "child error"
    );
    assert_eq!(num_computes.load(Ordering::SeqCst), 1);
}

// Java: ParallelEvaluatorTest.unexpectedErrorDep
#[test]
fn unexpected_error_dep() {
    for keep_going in [false, true] {
        for_each_mode(
            |t| {
                t.set_builder("my_error_value", |_, _| {
                    Err(SkyFunctionException::persistent(SomeOtherErrorException(
                        "error exception".into(),
                    ))
                    .into())
                })
                .add_error_dependency("top", "my_error_value", "recovered");
            },
            |ev, p| {
                let r = eval(ev, keep_going, p, &[k("top")]);
                singleton_error(&r, &k("top"));
            },
        );
    }
}

// Java: ParallelEvaluatorTest.unexpectedErrorDepOneLevelDown
#[test]
fn unexpected_error_dep_one_level_down() {
    for keep_going in [false, true] {
        for p in [1, 4] {
            let tester = new_tester();
            tester
                .set_builder("my_error_value", |_, _| {
                    Err(SkyFunctionException::persistent(SomeErrorException(
                        "error exception".into(),
                    ))
                    .into())
                })
                .add_dependency("parent", "my_error_value")
                .set_builder("top", move |_, env| {
                    match env.get_value_or_throw::<T, SomeErrorException>(T("parent"))? {
                        Ok(None) => return Ok(None),
                        Ok(Some(_)) => {}
                        Err(e) => assert_eq!(e, SomeErrorException("error exception".into())),
                    }
                    if keep_going {
                        Ok(Some("top".into()))
                    } else {
                        Err(SkyFunctionException::persistent(SomeErrorException(
                            "top exception".into(),
                        ))
                        .into())
                    }
                })
                .add_error_dependency("top", "my_error_value", "recovered");
            let ev = tester_evaluator(tester);
            let r = eval(&ev, keep_going, p, &[k("top")]);
            if !keep_going {
                singleton_error(&r, &k("top"));
            } else {
                assert!(!r.has_error(), "{r:?}");
                assert_eq!(*r.get(&T("top")).unwrap(), "top");
            }
        }
    }
}

// Java: ParallelEvaluatorTest.sameDepInTwoGroups
#[test]
fn same_dep_in_two_groups() {
    for same_first in [false, true] {
        for two_calls in [false, true] {
            for p in [1, 4] {
                let tester = new_tester();
                let leaves: Vec<SkyKey> = vec![k("leaf1"), k("leaf2"), k("leaf3")];
                tester
                    .set("leaf1", "leaf1")
                    .set("leaf2", "leaf2")
                    .set("leaf3", "leaf3")
                    .set("leaf4", "leaf4");
                tester.set_builder("top", move |_, env| {
                    env.get_values_and_exceptions(&leaves)?;
                    if two_calls && env.values_missing() {
                        return Ok(None);
                    }
                    let first = if same_first { k("leaf1") } else { k("leaf4") };
                    let second = if same_first { k("leaf4") } else { k("leaf3") };
                    env.get_values_and_exceptions(&[first, second])?;
                    if env.values_missing() {
                        return Ok(None);
                    }
                    Ok(Some("top".into()))
                });
                let ev = tester_evaluator(tester);
                eval(&ev, false, p, &[k("top")]);
                let r = eval(&ev, false, p, &[k("top")]);
                assert_eq!(*r.get(&T("top")).unwrap(), "top");
                // A key is recorded in the first group that requested it only.
                let deps = ev.get_direct_deps(&k("top"));
                assert_eq!(deps, vec![k("leaf1"), k("leaf2"), k("leaf3"), k("leaf4")]);
            }
        }
    }
}

// Java: ParallelEvaluatorTest.getValueOrThrowWithErrors
#[test]
fn get_value_or_throw_with_errors() {
    for keep_going in [false, true] {
        for p in [1, 4] {
            let tester = new_tester();
            let deps: Vec<SkyKey> = vec![k("child1"), k("child2"), k("child3")];
            tester
                .set_builder("errorChild", |_, _| {
                    Err(
                        SkyFunctionException::persistent(SomeErrorException("child error".into()))
                            .into(),
                    )
                })
                .set("child1", "child1")
                .set("child2", "child2")
                .set("child3", "child3")
                .set_builder("parent", move |_, env| {
                    match env.get_value_or_throw::<T, SomeErrorException>(T("errorChild"))? {
                        Ok(None) => return Ok(None),
                        Ok(Some(_)) => {}
                        Err(_) => {
                            // Recover from the child error.
                        }
                    }
                    env.get_values_and_exceptions(&deps)?;
                    if env.values_missing() {
                        return Ok(None);
                    }
                    Err(
                        SkyFunctionException::persistent(SomeErrorException("parent error".into()))
                            .into(),
                    )
                });
            let ev = tester_evaluator(tester);
            let r = eval(&ev, keep_going, p, &[k("parent")]);
            assert!(r.has_error());
            assert_eq!(
                exception_message(r.get_first_error().unwrap()),
                if keep_going {
                    "parent error"
                } else {
                    "child error"
                }
            );
        }
    }
}

// Java: ParallelEvaluatorTest.getValuesAndExceptions
#[test]
fn get_values_and_exceptions() {
    for p in [1, 4] {
        let tester = new_tester();
        let top_exception: SkyError = Arc::new(SomeErrorException("top exception".into()));
        let num_computes = Arc::new(AtomicUsize::new(0));
        tester
            .set("other", "other")
            .set("another", "another")
            .set_has_error("errorExpected", true);
        {
            let (top_exception, num_computes) = (top_exception.clone(), num_computes.clone());
            tester.set_builder("top", move |_, env| {
                let dep_keys = [k("other"), k("another"), k("errorExpected")];
                let skyframe_lookup_result = env.get_values_and_exceptions(&dep_keys)?;
                // PORT: Java's first run (numComputes == 1) finds nothing done and returns null;
                // the one run here is Java's second.
                assert_eq!(num_computes.fetch_add(1, Ordering::SeqCst), 0);
                let value1 = skyframe_lookup_result.get(&k("other"));
                assert!(value1.is_some());
                assert!(!env.values_missing());
                match skyframe_lookup_result.get_or_throw::<SomeErrorException>(&k("another")) {
                    Ok(value2) => {
                        assert!(value2.is_some());
                        assert!(!env.values_missing());
                    }
                    Err(e) => panic!("Should not have thrown {e}"),
                }
                match skyframe_lookup_result.get_or_throw::<SomeErrorException>(&k("errorExpected"))
                {
                    Ok(_) => panic!("Should throw"),
                    Err(_) => assert!(!env.values_missing()),
                }
                Err(
                    SkyFunctionException::from_cause(top_exception.clone(), Transience::Persistent)
                        .into(),
                )
            });
        }
        let ev = tester_evaluator(tester);
        let r = eval(&ev, true, p, &[k("top")]);
        assert!(r.has_error());
        assert!(Arc::ptr_eq(
            r.get_error(&k("top")).unwrap().get_exception().unwrap(),
            &top_exception
        ));
        assert_eq!(num_computes.load(Ordering::SeqCst), 1);
    }
}

// Java: ParallelEvaluatorTest.getValuesAndExceptionsWithErrors
#[test]
fn get_values_and_exceptions_with_errors() {
    for p in [1, 4] {
        let tester = new_tester();
        let child_exn: SkyError = Arc::new(SomeErrorException("child error".into()));
        let num_computes = Arc::new(AtomicUsize::new(0));
        {
            let child_exn = child_exn.clone();
            tester.set_builder("error", move |_, _| {
                Err(
                    SkyFunctionException::from_cause(child_exn.clone(), Transience::Persistent)
                        .into(),
                )
            });
        }
        {
            let num_computes = num_computes.clone();
            tester.set_builder("parent", move |_, env| {
                match env
                    .get_values_and_exceptions(&[k("error")])?
                    .get_or_throw::<SomeOtherErrorException>(&k("error"))
                {
                    Ok(value) => assert!(value.is_none()),
                    Err(e) => panic!("Should not have thrown {e}"),
                }
                num_computes.fetch_add(1, Ordering::SeqCst);
                assert!(env.values_missing());
                Ok(None)
            });
        }
        let ev = tester_evaluator(tester);
        let r = eval(&ev, true, p, &[k("parent")]);
        assert!(r.has_error());
        assert!(Arc::ptr_eq(
            r.get_error(&k("parent")).unwrap().get_exception().unwrap(),
            &child_exn
        ));
        // PORT: 2 in Java (the run before "error" is done, and the restart).
        assert_eq!(num_computes.load(Ordering::SeqCst), 1);
    }
}

// Java: ParallelEvaluatorTest.duplicateCycles
#[test]
fn duplicate_cycles() {
    for_each_mode(
        |t| {
            t.add_dependency("loop1", "loop2")
                .add_dependency("loop2", "loop1")
                .add_dependency("parent1", "loop1")
                .add_dependency("parent2", "loop2")
                .add_dependency("grandparent", "parent1")
                .add_dependency("grandparent", "parent2");
        },
        |ev, _| {
            let error_info = eval_value_in_error(ev, &k("grandparent"));
            let cycles: Vec<Vec<SkyKey>> = error_info
                .get_cycle_info()
                .iter()
                .map(|c| c.get_cycle().to_vec())
                .collect();
            // Skyframe doesn't automatically dedupe cycles that are the same except for entry
            // point.
            assert_eq!(cycles.len(), 2);
            // Java: CycleDeduper: cycles that are rotations of one another are the same.
            let mut unique: HashSet<Vec<String>> = HashSet::new();
            for cycle in &cycles {
                let mut names: Vec<String> = cycle.iter().map(|key| format!("{key:?}")).collect();
                let min = (0..names.len()).min_by_key(|&i| names[i].clone()).unwrap();
                names.rotate_left(min);
                unique.insert(names);
            }
            assert_eq!(unique.len(), 1);
        },
    );
}

// Java: ParallelEvaluatorTest.runDepOnErrorHaltsNoKeepGoingBuildEagerly
#[test]
fn run_dep_on_error_halts_no_keep_going_build_eagerly() {
    for child_error_cached in [false, true] {
        for handle_child_error in [false, true] {
            for p in [1, 4] {
                let tester = new_tester();
                tester.set_has_error("child", true);
                // The parent should be built exactly twice: once during normal evaluation and
                // once during error bubbling.
                let num_parent_invocations = Arc::new(AtomicUsize::new(0));
                let n = num_parent_invocations.clone();
                tester.set_builder("parent", move |_, env| {
                    let invocations = n.fetch_add(1, Ordering::SeqCst) + 1;
                    if handle_child_error {
                        match env.get_value_or_throw::<T, SomeErrorException>(T("child"))? {
                            Ok(value) => {
                                // On the first invocation, either the child error should already
                                // be cached and not propagated, or it should be computed freshly
                                // and not propagated. On the second build (error bubbling), the
                                // child error should be propagated.
                                assert!(value.is_none(), "bogus non-null value {value:?}");
                                assert_eq!(
                                    invocations, 1,
                                    "parent incorrectly re-computed during normal evaluation"
                                );
                                assert!(
                                    !env.in_error_bubbling(),
                                    "child error not propagated during error bubbling"
                                );
                                Ok(value.map(|v| (*v).clone()))
                            }
                            Err(_) => {
                                assert!(
                                    env.in_error_bubbling(),
                                    "child error propagated during normal evaluation"
                                );
                                assert_eq!(invocations, 2);
                                Ok(None)
                            }
                        }
                    } else if invocations == 1 {
                        assert!(
                            !env.in_error_bubbling(),
                            "parent's first computation should be during normal evaluation"
                        );
                        Ok(env.get_value(T("child"))?.map(|v| (*v).clone()))
                    } else {
                        assert_eq!(invocations, 2);
                        assert!(
                            env.in_error_bubbling(),
                            "parent incorrectly re-computed during normal evaluation"
                        );
                        Ok(env.get_value(T("child"))?.map(|v| (*v).clone()))
                    }
                });
                let ev = tester_evaluator(tester);
                if child_error_cached {
                    // Ensure that the child is already in the graph.
                    eval_value_in_error(&ev, &k("child"));
                }
                let r = eval(&ev, false, p, &[k("parent")]);
                assert_eq!(num_parent_invocations.load(Ordering::SeqCst), 2);
                assert!(r.get_error(&k("parent")).is_some());
            }
        }
    }
}

// Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:2741 ParallelEvaluatorTest.raceConditionWithNoKeepGoingErrors_FutureError
#[test]
fn race_condition_with_no_keep_going_errors_future_error() {
    use crate::graph_listener::{Context as ListenerContext, EventType, Order};
    for _ in 0..10 {
        let error_committed = Latch::new(1);
        let other_started = Latch::new(1);
        let other_parent_signaled = Latch::new(1);
        let error_parent_key = k("errorParentKey");
        let error_key = k("errorKey");
        let other_parent_key = k("otherParentKey");
        let num_other_parent_invocations = Arc::new(AtomicUsize::new(0));
        let num_error_parent_invocations = Arc::new(AtomicUsize::new(0));
        let tester = new_tester();
        {
            let n = num_other_parent_invocations.clone();
            tester.set_builder("otherParentKey", move |_, env| {
                let invocations = n.fetch_add(1, Ordering::SeqCst) + 1;
                assert_eq!(invocations, 1, "otherParentKey should not be restarted");
                Ok(env.get_value(T("otherKey"))?.map(|v| (*v).clone()))
            });
        }
        {
            let (other_started, error_committed) = (other_started.clone(), error_committed.clone());
            tester.set_builder("otherKey", move |_, _| {
                other_started.count_down();
                error_committed.wait("error didn't get committed to the graph in time");
                Ok(Some("other".into()))
            });
        }
        tester.set_builder("errorKey", move |_, _| {
            other_started.wait("other didn't start in time");
            Err(SkyFunctionException::persistent(SomeErrorException("error".into())).into())
        });
        {
            let n = num_error_parent_invocations.clone();
            tester.set_builder("errorParentKey", move |_, env| {
                let invocations = n.fetch_add(1, Ordering::SeqCst) + 1;
                match env.get_value_or_throw::<T, SomeErrorException>(T("errorKey"))? {
                    Ok(value) => {
                        assert!(value.is_none(), "bogus non-null value {value:?}");
                        if invocations == 1 {
                            Ok(None)
                        } else {
                            assert!(!env.in_error_bubbling());
                            panic!("RACE CONDITION: errorParentKey was restarted!");
                        }
                    }
                    Err(_) => {
                        assert!(
                            env.in_error_bubbling(),
                            "child error propagated during normal evaluation"
                        );
                        assert_eq!(invocations, 2);
                        Ok(None)
                    }
                }
            });
        }
        let ev = tester_evaluator(tester);
        {
            let (error_key, other_parent_key) = (error_key.clone(), other_parent_key.clone());
            ev.graph.listeners_for_testing.inject(Arc::new(
                move |key: &SkyKey, event_type: EventType, order: Order, _: &ListenerContext| {
                    if *key == error_key
                        && event_type == EventType::SetValue
                        && order == Order::After
                    {
                        error_committed.count_down();
                        other_parent_signaled.wait("otherParent didn't get signaled in time");
                        // We try to give some time for ParallelEvaluator to incorrectly
                        // re-evaluate 'otherParentKey'. This test case is testing for a real race
                        // condition and the 10ms time was chosen experimentally to give a true
                        // positive rate of 99.8% (without a sleep it has a 1% true positive
                        // rate). There's no good way to do this without sleeping.
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    if *key == other_parent_key
                        && event_type == EventType::Signal
                        && order == Order::After
                    {
                        other_parent_signaled.count_down();
                    }
                },
            ));
        }
        let r = eval(&ev, false, 8, &[other_parent_key, error_parent_key.clone()]);
        assert!(r.has_error());
        assert!(r.get_error(&error_parent_key).is_some(), "{r:?}");
    }
}

// Java: ParallelEvaluatorTest.cachedErrorsFromKeepGoingUsedOnNoKeepGoing
#[test]
fn cached_errors_from_keep_going_used_on_no_keep_going() {
    for_each_mode(
        |t| {
            t.add_dependency("parent1", "error")
                .set("parent1", "parent1")
                .add_dependency("parent2", "error")
                .set("parent2", "parent2")
                .set_has_error("error", true);
        },
        |ev, p| {
            let r = eval(ev, true, p, &[k("parent1")]);
            singleton_error(&r, &k("parent1"));
            let r = eval(ev, false, p, &[k("parent2")]);
            singleton_error(&r, &k("parent2"));
        },
    );
}

// Java: ParallelEvaluatorTest.cachedTopLevelErrorsShouldHaltNoKeepGoingBuildEarly
#[test]
fn cached_top_level_errors_should_halt_no_keep_going_build_early() {
    let tester = new_tester();
    tester.set_has_error("error", true);
    let ev = tester_evaluator(tester.clone());
    let r = eval(&ev, true, 2, &[k("error")]);
    singleton_error(&r, &k("error"));
    tester.set_builder("rogue", |_, _| {
        // This SkyFunction could do an arbitrarily bad computation, e.g. loop-forever. So we want
        // to make sure that it is never run when we want to fail-fast anyway.
        panic!("eval call should have already terminated");
    });
    let r = eval(&ev, false, 2, &[k("error"), k("rogue")]);
    assert_eq!(r.error_map().len(), 1);
    assert!(r.get_error(&k("error")).is_some());
    assert!(r.get_error(&k("rogue")).is_none());
}

// Java: ParallelEvaluatorTest.runUnhandledTransitiveErrors
#[test]
fn run_unhandled_transitive_errors() {
    for keep_going in [false, true] {
        for explicitly_propagate_error in [false, true] {
            for p in [1, 4] {
                let tester = new_tester();
                let error_propagated = Arc::new(AtomicBool::new(false));
                let ep = error_propagated.clone();
                tester
                    .set_builder("grandparent", move |_, env| {
                        match env.get_value_or_throw::<T, SomeErrorException>(T("parent"))? {
                            Ok(v) => Ok(v.map(|v| (*v).clone())),
                            Err(e) => {
                                ep.store(true, Ordering::SeqCst);
                                Err(SkyFunctionException::persistent(e).into())
                            }
                        }
                    })
                    .set_builder("parent", move |_, env| {
                        if explicitly_propagate_error {
                            match env.get_value_or_throw::<T, SomeErrorException>(T("child"))? {
                                Ok(v) => Ok(v.map(|v| (*v).clone())),
                                Err(e) => Err(SkyFunctionException::persistent(e).into()),
                            }
                        } else {
                            Ok(env.get_value(T("child"))?.map(|v| (*v).clone()))
                        }
                    })
                    .set_has_error("child", true);
                let ev = tester_evaluator(tester);
                let r = eval(&ev, keep_going, p, &[k("grandparent")]);
                assert!(error_propagated.load(Ordering::SeqCst));
                singleton_error(&r, &k("grandparent"));
            }
        }
    }
}

// Java: ParallelEvaluatorTest.testDepOnCachedNodeThatItselfDependsOnBothCycleAndError
#[test]
fn test_dep_on_cached_node_that_itself_depends_on_both_cycle_and_error() {
    for p in [1, 4] {
        let tester = new_tester();
        tester
            .add_dependency("cycle", "cycle")
            .set_has_error("error", true)
            .add_dependency("child", "cycle")
            .add_dependency("child", "error");
        let ev = tester_evaluator(tester.clone());
        let r = eval(&ev, true, p, &[k("child")]);
        let error = r.get_error(&k("child")).unwrap();
        assert_eq!(
            error.get_cycle_info(),
            &[CycleInfo::create_cycle_info(
                vec![k("child")],
                vec![k("cycle")]
            )]
        );
        assert!(exception_message(error).contains("error"));

        tester.set_builder("parent", |_, env| {
            let _unused_lookup_result = env.get_values_and_exceptions(&[k("child")])?;
            // env.valuesMissing() should always return true given the graph structure staged
            // above, regardless of the cached state. (This test case specifically stages a fully
            // cached graph state and picks on the getValuesAndExceptions method, because that was
            // the situation of the bug for which this is a regression test.)
            //
            // If childKey is legit not yet in the graph, then of course env.valuesMissing()
            // should return true.
            //
            // If childKey is in the graph, then env.valuesMissing() should still return true
            // because childKey transitively depends on a cycle.
            assert!(env.values_missing());
            Ok(None)
        });
        let r = eval(&ev, true, p, &[k("parent")]);
        let error = r.get_error(&k("parent")).unwrap();
        assert_eq!(
            error.get_cycle_info(),
            &[CycleInfo::create_cycle_info(
                vec![k("parent"), k("child")],
                vec![k("cycle")]
            )]
        );
        assert!(exception_message(error).contains("error"));
    }
}

/// An evaluator on `tester` with the extract-tag function, `EventFilter.FULL_STORAGE` and the
/// given progress receiver (Java: `makeEvaluator(graph, ..., EventFilter.FULL_STORAGE)`).
fn full_storage_evaluator(
    tester: Arc<Tester>,
    progress_receiver: Option<Arc<dyn EvaluationProgressReceiver>>,
) -> Evaluator {
    let mut b = EvaluatorBuilder::new()
        .client(tester.clone())
        .function(T::FUNCTION, TaggingTestFunction(tester))
        .event_filter(Arc::new(<dyn EventFilter>::FULL_STORAGE));
    if let Some(r) = progress_receiver {
        b = b.progress_receiver(r);
    }
    b.build()
}

// Java: ParallelEvaluatorTest.fullEventStorage_unstoredEvent_reportedImmediately_notReplayed
// PORT: Java makes a new ParallelEvaluator, with a new EmittedEventState, per evaluation; the
// evaluator's state is cleared here.
#[test]
fn full_event_storage_unstored_event_reported_immediately_not_replayed() {
    for event_type in [SkyframeEventType::Event, SkyframeEventType::Post] {
        let reported_events = Arc::new(StoredEventHandler::new());
        let evaluated = Arc::new(AtomicBool::new(false));
        let unstored_event = event_type.create_unstored();
        let tester = new_tester();
        {
            let (evaluated, unstored_event, reported_events) = (
                evaluated.clone(),
                unstored_event.clone(),
                reported_events.clone(),
            );
            tester.set_builder("key", move |_, env| {
                evaluated.store(true, Ordering::SeqCst);
                unstored_event.report_to(env.listener());
                event_type.assert_results(&reported_events, &[&unstored_event]);
                Ok(Some("value".into()))
            });
        }
        let ev = full_storage_evaluator(tester, None);
        ev.evaluate(&[k("key")], &ctx_p(reported_events.clone(), false, 2))
            .unwrap();
        assert!(evaluated.load(Ordering::SeqCst));
        event_type.assert_results(&reported_events, &[&unstored_event]);

        reported_events.clear();
        evaluated.store(false, Ordering::SeqCst);
        ev.emitted_event_state().clear();
        ev.evaluate(&[k("key")], &ctx_p(reported_events.clone(), false, 2))
            .unwrap();
        assert!(!evaluated.load(Ordering::SeqCst));
        event_type.assert_results(&reported_events, &[]);
    }
}

// Java: ParallelEvaluatorTest.fullEventStorage_storedEvent_reportedAfterSkyFunctionCompletes_replayed
// PORT: a new EmittedEventState per evaluation, as above.
#[test]
fn full_event_storage_stored_event_reported_after_sky_function_completes_replayed() {
    for event_type in [SkyframeEventType::Event, SkyframeEventType::Post] {
        let reported_events = Arc::new(StoredEventHandler::new());
        let tag = "this is the tag";
        let evaluated_mid = Arc::new(AtomicBool::new(false));
        let stored_event = event_type.create_stored();
        let tagged_event = stored_event.with_tag(tag);
        let tester = new_tester();
        {
            let (tagged_event, reported_events) = (tagged_event.clone(), reported_events.clone());
            tester.set_builder("top", move |_, env| {
                if env.get_value(T("mid"))?.is_none() {
                    return Ok(None);
                }
                event_type.assert_results(&reported_events, &[&tagged_event]);
                Ok(Some("topValue".into()))
            });
        }
        {
            let (evaluated_mid, stored_event, reported_events) = (
                evaluated_mid.clone(),
                stored_event.clone(),
                reported_events.clone(),
            );
            tester
                .set_builder("mid", move |_, env| {
                    evaluated_mid.store(true, Ordering::SeqCst);
                    stored_event.report_to(env.listener());
                    event_type.assert_results(&reported_events, &[]);
                    if env.get_value(T("bottom"))?.is_none() {
                        return Ok(None);
                    }
                    Ok(Some("midValue".into()))
                })
                .with("mid", |s| s.tag = Some(tag.to_string()))
                .set("bottom", "depValue");
        }
        let ev = full_storage_evaluator(tester, None);
        ev.evaluate(&[k("top")], &ctx_p(reported_events.clone(), false, 2))
            .unwrap();
        assert!(evaluated_mid.load(Ordering::SeqCst));
        event_type.assert_results(&reported_events, &[&tagged_event]);

        reported_events.clear();
        evaluated_mid.store(false, Ordering::SeqCst);
        ev.emitted_event_state().clear();
        ev.evaluate(&[k("top")], &ctx_p(reported_events.clone(), false, 2))
            .unwrap();
        assert!(!evaluated_mid.load(Ordering::SeqCst));
        event_type.assert_results(&reported_events, &[&tagged_event]);
    }
}

/// An `EvaluationProgressReceiver` that records the keys given to `enqueueing` and `evaluated`.
#[derive(Default)]
struct RecordingReceiver {
    enqueued: Mutex<HashSet<SkyKey>>,
    evaluated: Mutex<HashMap<SkyKey, usize>>,
}

impl EvaluationProgressReceiver for RecordingReceiver {
    fn enqueueing(&self, sky_key: &SkyKey) {
        self.enqueued.lock().insert(sky_key.clone());
    }
    fn evaluated(
        &self,
        sky_key: &SkyKey,
        _state: EvaluationState,
        _new_value: Option<&SkyValue>,
        _new_error: Option<&ErrorInfo>,
        _direct_deps: Option<&GroupedDeps>,
    ) {
        *self.evaluated.lock().entry(sky_key.clone()).or_default() += 1;
    }
}

impl RecordingReceiver {
    fn evaluated_keys(&self) -> HashSet<SkyKey> {
        self.evaluated.lock().keys().cloned().collect()
    }
    fn clear(&self) {
        self.enqueued.lock().clear();
        self.evaluated.lock().clear();
    }
}

// Java: ParallelEvaluatorTest.signalValueEnqueuedAndEvaluated
#[test]
fn signal_value_enqueued_and_evaluated() {
    let receiver = Arc::new(RecordingReceiver::default());
    let tester = new_tester();
    tester
        .add_dependency("top1", "d1")
        .add_dependency("top1", "d2")
        .add_dependency("top2", "d3")
        .with("top3", |_| {});
    let ev = EvaluatorBuilder::new()
        .client(tester.clone())
        .function(T::FUNCTION, TestFunction)
        .progress_receiver(receiver.clone())
        .build();
    assert!(receiver.enqueued.lock().is_empty());
    assert!(receiver.evaluated.lock().is_empty());

    tester.set("d1", "1").set("d2", "2").set("d3", "3");

    let set = |keys: &[&'static str]| -> HashSet<SkyKey> { keys.iter().map(|n| k(n)).collect() };
    eval(&ev, false, 200, &[k("top1")]);
    assert_eq!(*receiver.enqueued.lock(), set(&["top1", "d1", "d2"]));
    assert_eq!(receiver.evaluated_keys(), set(&["top1", "d1", "d2"]));
    receiver.clear();

    eval(&ev, false, 200, &[k("top2")]);
    assert_eq!(*receiver.enqueued.lock(), set(&["top2", "d3"]));
    assert_eq!(receiver.evaluated_keys(), set(&["top2", "d3"]));
    receiver.clear();

    eval(&ev, false, 200, &[k("top1")]);
    assert!(receiver.enqueued.lock().is_empty());
    assert_eq!(receiver.evaluated_keys(), set(&["top1"]));
}

// Java: ParallelEvaluatorTest.topLevelKeyBuiltAsDepOfAnotherTopLevelKey_reportedToProgressReceiverOnce
// PORT: Java's direct executor evaluates "parent" inline, so "child" is built by the time the loop
// over the roots reaches it; one root worker does the same here.
#[test]
fn top_level_key_built_as_dep_of_another_top_level_key_reported_to_progress_receiver_once() {
    let tester = new_tester();
    tester
        .set("child", "child")
        .add_dependency("parent", "child");
    let receiver = Arc::new(RecordingReceiver::default());
    let ev = full_storage_evaluator(tester, Some(receiver.clone()));

    let r = eval(&ev, false, 1, &[k("parent"), k("child")]);
    assert!(!r.has_error());
    assert_eq!(receiver.evaluated.lock()[&k("child")], 1);
    assert_eq!(receiver.evaluated.lock()[&k("parent")], 1);

    // Nodes that were done before the evaluation began are still reported.
    let r = eval(&ev, false, 1, &[k("parent"), k("child")]);
    assert!(!r.has_error());
    assert_eq!(receiver.evaluated.lock()[&k("child")], 2);
    assert_eq!(receiver.evaluated.lock()[&k("parent")], 2);
}

// Java: ParallelEvaluatorTest.runPartialResultOnInterruption
// PORT: Java's latch counts two runs of "fast" (it restarts once for "leaf"); it runs once here.
#[test]
fn run_partial_result_on_interruption() {
    for build_fast_first in [false, true] {
        // One run for fastKey's builder and one for the start of waitKey's builder.
        let all_values_ready = Latch::new(2);
        let tester = new_tester();
        {
            let all_values_ready = all_values_ready.clone();
            tester.set_builder("wait", move |_, env| {
                all_values_ready.count_down();
                // Java: Thread.sleep(10000), interrupted.
                let deadline = std::time::Instant::now() + WAIT_TIMEOUT;
                while std::time::Instant::now() < deadline {
                    env.check_interrupted()?;
                    std::thread::sleep(Duration::from_millis(1));
                }
                panic!("Should have been interrupted");
            });
        }
        tester
            .set_chained(
                "fast",
                Chained {
                    notify_finish: Some(all_values_ready.clone()),
                    value: Some("fast"),
                    deps: vec!["leaf"],
                    ..Chained::default()
                },
            )
            .set("leaf", "leaf");
        let receiver = Arc::new(RecordingReceiver::default());
        let ev = Arc::new(full_storage_evaluator(tester, Some(receiver.clone())));
        if build_fast_first {
            eval(&ev, false, 4, &[k("fast")]);
            receiver.clear();
        }
        let ev2 = ev.clone();
        let eval_thread =
            std::thread::spawn(move || ev2.evaluate(&[k("wait"), k("fast")], &ctx(true, 4)).err());
        all_values_ready.wait("values not ready");
        ev.interrupt();
        assert_eq!(eval_thread.join().unwrap(), Some(Interrupted));
        ev.clear_interrupt();
        if build_fast_first {
            // If leafKey was already built, it is not reported to the receiver.
            assert_eq!(receiver.evaluated_keys(), HashSet::from([k("fast")]));
        } else {
            // On first time being built, leafKey is registered too.
            assert_eq!(
                receiver.evaluated_keys(),
                HashSet::from([k("fast"), k("leaf")])
            );
        }
    }
}

// Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:2880 ParallelEvaluatorTest.declaresDifferentDepsAfterRestart
/// Explicit test that we tolerate a SkyFunction that declares different [sequences of] deps each
/// restart. Such behavior from a SkyFunction isn't desired, but Bazel-on-Skyframe does indeed do
/// this.
#[test]
#[ignore = "restart model (lib.rs `Model`): the test's function declares a dep, expects it \
            missing (`checkState(env.valuesMissing())`) and returns null, three runs in a row; \
            the blocking engine computes the dep in the request (values are not missing) and \
            never restarts a function"]
fn declares_different_deps_after_restart() {
    let tester = new_tester();
    tester.set("grandChild1", "grandChild1");
    tester
        .add_dependency("child1", "grandChild1")
        .with("child1", |s| s.value = Some("child1".into()));
    tester.set("grandChild2", "grandChild2");
    tester.set("child2", "child2");
    let num_computes = Arc::new(AtomicUsize::new(0));
    {
        let num_computes = num_computes.clone();
        tester.set_builder("parent", move |_, env| {
            match num_computes.fetch_add(1, Ordering::SeqCst) + 1 {
                1 => {
                    env.get_value(T("child1"))?;
                    blaze_util::check_state!(env.values_missing());
                    Ok(None)
                }
                2 => {
                    env.get_value(T("child2"))?;
                    blaze_util::check_state!(env.values_missing());
                    Ok(None)
                }
                3 => Ok(Some("the third time's the charm!".into())),
                _ => panic!("IllegalStateException"),
            }
        });
    }
    let ev = tester_evaluator(tester);
    // Java: DeterministicHelper.DeterministicProcessableGraph.
    ev.deterministic_for_testing.store(true, Ordering::SeqCst);
    let r = eval(&ev, false, 8, &[k("parent")]);
    assert!(!r.has_error(), "{r:?}");
    assert_eq!(*r.get(&T("parent")).unwrap(), "the third time's the charm!");
}

// Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:4239 ParallelEvaluatorTest.customKeepGoingPredicate_sameForAllKeys
// PORT: Java's evaluator is made with the predicate and no context; here the context carries the
// predicate, and its flag is the opposite value, which the predicate overrides.
#[test]
fn custom_keep_going_predicate_same_for_all_keys() {
    for keep_going in [false, true] {
        let receiver = Arc::new(RecordingReceiver::default());
        let tester = new_tester();
        tester.set_has_error("error", true);
        tester.add_dependency("parent", "mid");
        tester.add_dependency("mid", "error");
        let ev = full_storage_evaluator(tester, Some(receiver.clone()));

        let keep_going_predicate: KeepGoingPredicate = Arc::new(move |_| keep_going);
        let r = ev
            .evaluate(
                &[k("parent")],
                &EvaluationContext {
                    keep_going_predicate: Some(keep_going_predicate),
                    ..ctx(!keep_going, 8)
                },
            )
            .unwrap();

        assert!(r.has_error());
        if keep_going {
            assert_eq!(receiver.evaluated_keys().len(), 3, "{keep_going}");
        } else {
            // errorKey
            assert_eq!(receiver.evaluated_keys().len(), 1, "{keep_going}");
        }
    }
}

// Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:4283 ParallelEvaluatorTest.customKeepGoingPredicate_differentPerKey
// PORT: Java's evaluator is made with the predicate and no context; here the context carries the
// predicate (its flag, false, is not read).
#[test]
fn custom_keep_going_predicate_different_per_key() {
    let receiver = Arc::new(RecordingReceiver::default());
    let tester = new_tester();
    tester.set_has_error("error", true);
    tester.add_dependency("parent", "mid");
    tester.add_dependency("mid", "error");
    let ev = full_storage_evaluator(tester, Some(receiver.clone()));

    let error_key = k("error");
    let force_keep_going_on_error_key_predicate: KeepGoingPredicate =
        Arc::new(move |key| *key == error_key);
    let r = ev
        .evaluate(
            &[k("parent")],
            &EvaluationContext {
                keep_going_predicate: Some(force_keep_going_on_error_key_predicate),
                ..ctx(false, 8)
            },
        )
        .unwrap();

    assert!(r.has_error());
    // errorKey and midKey
    assert_eq!(receiver.evaluated_keys().len(), 2, "{r:?}");
}

/// The key of the `testParallelSkyFunctionComputation_*` tests (Java's `skyKey("parentKey")`); its
/// value is a `String` (Java's `StringValue`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ExecutorTestParentKey;

impl Key for ExecutorTestParentKey {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("PARALLEL_SKY_FUNCTION_TEST");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
}

/// Java: `10 + new Random().nextInt(20)`: an arbitrary count of runnables, 10 to 29, different
/// from run to run.
fn arbitrary_runnable_count() -> usize {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("after the epoch")
        .subsec_nanos();
    10 + (nanos as usize % 20)
}

/// Java's `isSameInstanceAs` for two handles of the executor.
fn same_executor(
    a: &Arc<dyn blaze_util::concurrent::quiescing_executor::QuiescingExecutor>,
    b: &Arc<dyn blaze_util::concurrent::quiescing_executor::QuiescingExecutor>,
) -> bool {
    std::ptr::addr_eq(Arc::as_ptr(a), Arc::as_ptr(b))
}

// Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:4115 ParallelEvaluatorTest.evalParallelSkyFunctionAndVerifyResults
fn eval_parallel_sky_function_and_verify_results(
    test_function: impl Fn(&mut Environment<'_>) -> ComputeResult + Send + Sync + 'static,
    test_executor: Arc<dyn blaze_util::concurrent::quiescing_executor::QuiescingExecutor>,
    actual_runnable_count: &std::sync::atomic::AtomicUsize,
    expect_runnable_count: usize,
) {
    let ev = EvaluatorBuilder::new()
        .function(
            ExecutorTestParentKey::FUNCTION,
            move |_: &SkyKey, env: &mut Environment<'_>| test_function(env),
        )
        .build();
    let ctx = EvaluationContext {
        executor: Some(test_executor),
        ..ctx(false, 10)
    };
    let result = ev
        .evaluate(&[SkyKey::new(ExecutorTestParentKey)], &ctx)
        .expect("not interrupted");
    assert!(!result.has_error(), "{result:?}");
    assert_eq!(
        result
            .get(&ExecutorTestParentKey)
            .map(|v| (*v).clone())
            .as_deref(),
        Some("parentValue")
    );
    assert_eq!(
        actual_runnable_count.load(std::sync::atomic::Ordering::SeqCst),
        expect_runnable_count
    );
}

// Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:4151 ParallelEvaluatorTest.testParallelSkyFunctionComputation_runnablesOnBothCurrentAndExternalThreads
#[test]
fn test_parallel_sky_function_computation_runnables_on_both_current_and_external_threads() {
    use blaze_util::concurrent::abstract_queue_visitor::AbstractQueueVisitor;
    use blaze_util::concurrent::count_down_latch::CountDownLatch;
    use blaze_util::concurrent::executor::Runnable;
    use blaze_util::concurrent::quiescing_executor::QuiescingExecutor;
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let test_executor: Arc<dyn QuiescingExecutor> = Arc::new(AbstractQueueVisitor::create(
        "test-pool",
        10,
        Arc::new(ParallelEvaluatorErrorClassifier::instance()),
    ));
    let actual_runnable_count = Arc::new(AtomicUsize::new(0));
    let expect_runnable_count = arbitrary_runnable_count();

    let test_function = {
        let test_executor = test_executor.clone();
        let actual_runnable_count = actual_runnable_count.clone();
        move |env: &mut Environment<'_>| -> ComputeResult {
            let count_down_latch = Arc::new(CountDownLatch::new(expect_runnable_count as u64));
            let runnables_queue: Arc<Mutex<VecDeque<Runnable>>> = Arc::default();
            for _ in 0..expect_runnable_count {
                let (actual_runnable_count, count_down_latch) =
                    (actual_runnable_count.clone(), count_down_latch.clone());
                runnables_queue.lock().push_back(Box::new(move || {
                    actual_runnable_count.fetch_add(1, Ordering::SeqCst);
                    count_down_latch.count_down();
                }));
            }

            let drain_queue = {
                let runnables_queue = runnables_queue.clone();
                move || {
                    loop {
                        let next = runnables_queue.lock().pop_front();
                        let Some(next) = next else { break };
                        next();
                    }
                }
            };

            let executor = env.get_parallel_evaluation_executor();
            assert!(same_executor(&executor, &test_executor));
            for _ in 0..expect_runnable_count {
                executor.execute(Box::new(drain_queue.clone()));
            }

            // After dispatching Runnables to threads on the executor, it is preferred that
            // current thread also participates in executing some (or even all) runnables. It is
            // possible that other threads on the executor are all busy and will not be available
            // for a fairly long time. So having the current thread participate will prevent
            // current thread from being completely idle while waiting for the runnableQueue to be
            // fully drained.
            drain_queue();

            // It is possible that the last runnable executed on the current thread ends earlier
            // than what are executed on the other threads. So we need to wait for all necessary
            // computations to complete before returning.
            count_down_latch.await_().map_err(|_| Interrupted)?;
            Ok(Some(Arc::new("parentValue".to_string()) as SkyValue))
        }
    };

    eval_parallel_sky_function_and_verify_results(
        test_function,
        test_executor,
        &actual_runnable_count,
        expect_runnable_count,
    );
}

// Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:4206 ParallelEvaluatorTest.testParallelSkyFunctionComputation_runnablesOnExternalThreadsOnly
#[test]
fn test_parallel_sky_function_computation_runnables_on_external_threads_only() {
    use blaze_util::concurrent::abstract_queue_visitor::AbstractQueueVisitor;
    use blaze_util::concurrent::count_down_latch::CountDownLatch;
    use blaze_util::concurrent::quiescing_executor::QuiescingExecutor;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let test_executor: Arc<dyn QuiescingExecutor> = Arc::new(AbstractQueueVisitor::create(
        "test-pool",
        10,
        Arc::new(ParallelEvaluatorErrorClassifier::instance()),
    ));
    let actual_runnable_count = Arc::new(AtomicUsize::new(0));
    let expect_runnable_count = arbitrary_runnable_count();

    let test_function = {
        let test_executor = test_executor.clone();
        let actual_runnable_count = actual_runnable_count.clone();
        move |env: &mut Environment<'_>| -> ComputeResult {
            let count_down_latch = Arc::new(CountDownLatch::new(expect_runnable_count as u64));
            let executor = env.get_parallel_evaluation_executor();
            assert!(same_executor(&executor, &test_executor));
            for _ in 0..expect_runnable_count {
                let (actual_runnable_count, count_down_latch) =
                    (actual_runnable_count.clone(), count_down_latch.clone());
                executor.execute(Box::new(move || {
                    actual_runnable_count.fetch_add(1, Ordering::SeqCst);
                    count_down_latch.count_down();
                }));
            }

            // We have to wait for all execution dispatched to external threads to complete before
            // returning.
            count_down_latch.await_().map_err(|_| Interrupted)?;
            Ok(Some(Arc::new("parentValue".to_string()) as SkyValue))
        }
    };

    eval_parallel_sky_function_and_verify_results(
        test_function,
        test_executor,
        &actual_runnable_count,
        expect_runnable_count,
    );
}

use crate::graph_listener::{Context as ListenerContext, EventType, Order};
use blaze_util::concurrent::listenable_future::{ListenableFuture as _, SettableFuture};

/// Runs `f` on a thread and fails the test if it has not returned after a minute: a function that
/// waits for a future nobody completes (the restart checks below, until stage 0b) then fails the
/// test instead of hanging it.
fn within_a_minute<R: Send + 'static>(f: impl FnOnce() -> R + Send + 'static) -> R {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(Duration::from_secs(60))
        .expect("the evaluation failed or hung")
}

// Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:238 ParallelEvaluatorTest.enqueueDoneFuture
/// PORT: the Rust future carries no value (blaze_util's `SettableFuture` only completes); the
/// value Java's future holds is the function's own.
#[test]
fn enqueue_done_future() {
    let parent_key = k("parentKey");
    let tester = new_tester();
    tester.set_builder("parentKey", |_, env| {
        let future = SettableFuture::create();
        future.set();
        env.depend_on_future(future)?;
        assert!(!env.values_missing());
        Ok(Some("good".into()))
    });
    let ev = tester_evaluator(tester);
    let result = eval(&ev, false, 2, std::slice::from_ref(&parent_key));
    assert!(!result.has_error());
    assert_eq!(
        result.get(&T("parentKey")).as_deref().map(String::as_str),
        Some("good")
    );
}

// Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:262 ParallelEvaluatorTest.enqueueBadFuture
/// PORT: the Rust future carries no exception; the failure the Java future completes with
/// (`UnsupportedOperationException`) is kept beside it, set before the future completes.
#[test]
#[ignore = "stage 0b: dependOnFuture's restart (the function returns null with the future pending and runs again once it is done; the blocking form waits instead)"]
fn enqueue_bad_future() {
    within_a_minute(|| {
        let parent_key = k("parentKey");
        let done_latch = Latch::new(1);
        let tester = new_tester();
        // The function's field.
        let state: Arc<Mutex<Option<(Arc<SettableFuture>, Arc<Mutex<Option<String>>>)>>> =
            Arc::default();
        {
            let done_latch = done_latch.clone();
            tester.set_builder("parentKey", move |_, env| {
                let pending = state.lock().clone();
                let Some((future, failure)) = pending else {
                    let future = SettableFuture::create();
                    let failure: Arc<Mutex<Option<String>>> = Arc::default();
                    *state.lock() = Some((future.clone(), failure.clone()));
                    {
                        let (future, failure, done_latch) =
                            (future.clone(), failure.clone(), done_latch.clone());
                        std::thread::spawn(move || {
                            done_latch.wait("the external dep was not added");
                            *failure.lock() = Some("UnsupportedOperationException".to_owned());
                            future.set();
                        });
                    }
                    env.depend_on_future(future)?;
                    assert!(env.values_missing());
                    return Ok(None);
                };
                assert!(future.is_done());
                assert_eq!(
                    failure.lock().as_deref(),
                    Some("UnsupportedOperationException")
                );
                Ok(Some("Caught!".into()))
            });
        }
        let ev = tester_evaluator(tester);
        {
            let parent_key = parent_key.clone();
            ev.graph.listeners_for_testing.inject(Arc::new(
                move |key: &SkyKey, event_type: EventType, _: Order, _: &ListenerContext| {
                    // NodeEntry.addExternalDep is called as part of bookkeeping at the end of
                    // AbstractParallelEvaluator.Evaluate#run.
                    if *key == parent_key && event_type == EventType::AddExternalDep {
                        done_latch.count_down();
                    }
                },
            ));
        }
        let result = eval(&ev, false, 2, std::slice::from_ref(&parent_key));
        assert!(!result.has_error());
        assert_eq!(
            result.get(&T("parentKey")).as_deref().map(String::as_str),
            Some("Caught!")
        );
    })
}

// Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:310 ParallelEvaluatorTest.dependsOnKeyAndFuture
#[test]
#[ignore = "stage 0b: dependOnFuture's restart (the function returns null with the future pending and runs again once it is done; the blocking form waits instead)"]
fn depends_on_key_and_future() {
    within_a_minute(|| {
        let parent_key = k("parentKey");
        let child_key = k("childKey");
        let done_latch = Latch::new(1);
        let tester = new_tester();
        tester.set("childKey", "child");
        // The function's field.
        let state: Arc<Mutex<Option<Arc<SettableFuture>>>> = Arc::default();
        {
            let done_latch = done_latch.clone();
            tester.set_builder("parentKey", move |_, env| {
                let child = env.get_value(T("childKey"))?;
                let pending = state.lock().clone();
                let Some(future) = pending else {
                    assert!(child.is_none());
                    let future = SettableFuture::create();
                    *state.lock() = Some(future.clone());
                    env.depend_on_future(future.clone())?;
                    assert!(env.values_missing());
                    let done_latch = done_latch.clone();
                    std::thread::spawn(move || {
                        done_latch.wait("childKey was not set");
                        future.set();
                    });
                    return Ok(None);
                };
                assert_eq!(child.as_deref().map(String::as_str), Some("child"));
                assert!(future.is_done());
                Ok(Some("All done!".into()))
            });
        }
        let ev = tester_evaluator(tester);
        {
            let child_key = child_key.clone();
            ev.graph.listeners_for_testing.inject(Arc::new(
                move |key: &SkyKey, event_type: EventType, _: Order, _: &ListenerContext| {
                    if *key == child_key && event_type == EventType::SetValue {
                        done_latch.count_down();
                    }
                },
            ));
        }
        let result = eval(&ev, false, 2, std::slice::from_ref(&parent_key));
        assert!(!result.has_error());
        assert_eq!(
            result.get(&T("parentKey")).as_deref().map(String::as_str),
            Some("All done!")
        );
    })
}

/// The blocking form of `dependOnFuture`: a function that depends on a pending future waits for
/// it and goes on in the same run once another thread completes it, with no value missing.
///
/// PORT: Blaze only (Java returns null and restarts the function; stage 0b brings that form).
#[test]
fn depend_on_future_waits_for_a_pending_future() {
    within_a_minute(|| {
        let runs = Arc::new(AtomicUsize::new(0));
        let tester = new_tester();
        {
            let runs = runs.clone();
            tester.set_builder("parentKey", move |_, env| {
                runs.fetch_add(1, Ordering::SeqCst);
                let future = SettableFuture::create();
                {
                    let future = future.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(50));
                        future.set();
                    });
                }
                env.depend_on_future(future.clone())?;
                assert!(future.is_done());
                assert!(!env.values_missing());
                Ok(Some("done".into()))
            });
        }
        let ev = tester_evaluator(tester);
        let result = eval(&ev, false, 2, &[k("parentKey")]);
        assert!(!result.has_error());
        assert_eq!(
            result.get(&T("parentKey")).as_deref().map(String::as_str),
            Some("done")
        );
        assert_eq!(runs.load(Ordering::SeqCst), 1);
    })
}

/// The blocking form of `dependOnFuture`, interrupted: the evaluation is interrupted while a
/// function waits for a future, the wait ends with `Interrupted` and the future is cancelled, as
/// Java cancels the external deps of a function whose evaluation did not complete
/// (AbstractParallelEvaluator.java:802-806 `cancelExternalDeps`).
///
/// PORT: Blaze only (the wait is the blocking form's; stage 0b brings Java's).
#[test]
fn depend_on_future_is_cancelled_when_the_evaluation_is_interrupted() {
    within_a_minute(|| {
        let waiting = Latch::new(1);
        let future = SettableFuture::create();
        let tester = new_tester();
        {
            let (waiting, future) = (waiting.clone(), future.clone());
            tester.set_builder("parentKey", move |_, env| {
                waiting.count_down();
                env.depend_on_future(future.clone())?;
                panic!("the wait for a future nobody completes returned");
            });
        }
        let ev = tester_evaluator(tester);
        let interrupt = ev.interrupt_flag();
        std::thread::spawn(move || {
            waiting.wait("the function did not start");
            std::thread::sleep(Duration::from_millis(50));
            interrupt.store(true, Ordering::SeqCst);
        });
        assert!(ev.evaluate(&[k("parentKey")], &ctx(false, 2)).is_err());
        assert!(future.is_cancelled());
    })
}

/// `dependOnFuture` during error bubbling: no wait. A function re-run by error bubbling depends on
/// a pending future that nothing completes, before it requests its dep in error; the call returns
/// at once with the future recorded, `values_missing()` is true, and the evaluation ends with the
/// dep's error. Java's `dependOnFuture` only records the future in every mode
/// (AbstractSkyFunctionEnvironment.java:105-115), and bubbling neither waits for nor cancels it
/// (ParallelEvaluator.java:290 `bubbleErrorUp`). Review A-1 of 2026-12-22.
///
/// PORT: Blaze only (in normal evaluation the blocking form waits; stage 0b brings Java's).
#[test]
fn depend_on_future_does_not_wait_during_error_bubbling() {
    within_a_minute(|| {
        let future = SettableFuture::create();
        let bubbling_returned = Arc::new(AtomicBool::new(false));
        let tester = new_tester();
        tester.set_has_error("error", true);
        {
            let (future, bubbling_returned) = (future.clone(), bubbling_returned.clone());
            tester.set_builder("parent", move |_, env| {
                if env.in_error_bubbling() {
                    env.depend_on_future(future.clone())?;
                    assert!(env.values_missing());
                    assert!(!future.is_done());
                    env.get_value(T("error"))?;
                    bubbling_returned.store(true, Ordering::SeqCst);
                    return Ok(None);
                }
                env.get_value(T("error"))?;
                Ok(None)
            });
        }
        let ev = tester_evaluator(tester);
        let result = eval(&ev, false, 2, &[k("parent")]);
        assert!(result.has_error());
        assert!(bubbling_returned.load(Ordering::SeqCst));
        assert!(!future.is_done());
        assert!(!future.is_cancelled());
    })
}

// ---------------------------------------------------------------------------------------------
// SkyKeyComputeState (Environment::get_state).

use crate::{
    ClassToInstanceMapSkyKeyComputeState, SkyKeyComputeState, UnnecessaryTemporaryStateDropper,
    UnnecessaryTemporaryStateDropperReceiver,
};
use std::sync::Weak;

/// Java: `GcFinalization.awaitClear(ref)`: waits until nothing holds the referent. A Rust object
/// is freed when its last `Arc` goes, so this waits for its holders to let it go.
fn await_clear<S>(weak: &Weak<S>) {
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    while weak.strong_count() > 0 {
        assert!(
            std::time::Instant::now() < deadline,
            "the state is still held after a minute"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The number of this call of `key`'s function (Java: `AtomicLongMap.incrementAndGet`).
fn count_call(num_calls: &Mutex<HashMap<&'static str, usize>>, key: &T) -> usize {
    let mut num_calls = num_calls.lock();
    let n = num_calls.entry(key.0).or_insert(0);
    *n += 1;
    *n
}

/// A state of the compute-state tests: its place in the order of creation and its usage count.
struct CountedState {
    instance_count: usize,
    usage_count: AtomicUsize,
}
impl SkyKeyComputeState for CountedState {}

fn counted_state(counter: &Arc<AtomicUsize>) -> impl FnOnce() -> CountedState + use<> {
    let counter = counter.clone();
    move || CountedState {
        instance_count: counter.fetch_add(1, Ordering::SeqCst) + 1,
        usage_count: AtomicUsize::new(0),
    }
}

// Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:3014 ParallelEvaluatorTest.skyKeyComputeState
/// Test for the basic functionality of SkyKeyComputeState.
#[test]
#[ignore = "stage 0b: restarts (the test counts a second run of key1 and key2 after their dep was missing; here a function runs once)"]
fn sky_key_compute_state() {
    // When we have 3 nodes: key1, key2, key3.
    // (with dependency graph key1 -> key2; key2 -> key3, to be declared later in this test)
    // (and we'll be evaluating key1 later in this test)
    // And an SkyKeyComputeState implementation that tracks global instance counts and
    // per-instance usage counts,
    let global_state_instance_counter = Arc::new(AtomicUsize::new(0));
    // And a SkyFunction for these nodes,
    let num_calls: Arc<Mutex<HashMap<&'static str, usize>>> = Arc::default();
    let state_for_key2_ref: Arc<Mutex<Weak<CountedState>>> = Arc::default();
    let state_for_key3_ref: Arc<Mutex<Weak<CountedState>>> = Arc::default();
    let ev = {
        let (state_for_key2_ref, state_for_key3_ref) =
            (state_for_key2_ref.clone(), state_for_key3_ref.clone());
        // Whose #compute is such that
        evaluator_with(move |t, env| {
            let state = env.get_state(counted_state(&global_state_instance_counter));
            let usage_count = state.usage_count.fetch_add(1, Ordering::SeqCst) + 1;
            let num_calls_for_key = count_call(&num_calls, t);
            // The number of calls to #compute is expected to be equal to the number of usages of
            // the state for that key,
            assert_eq!(usage_count, num_calls_for_key);
            match t.0 {
                "key1" => {
                    // And the semantics for key1 are:

                    // The state for key1 is expected to be the first one created (since key1 is
                    // expected to be the first node we attempt to compute).
                    assert_eq!(state.instance_count, 1);
                    // And key1 declares a dep on key2,
                    if env.get_value(T("key2"))?.is_none() {
                        // (And that dep is expected to be missing on the initial #compute call
                        // for key1)
                        assert_eq!(num_calls_for_key, 1);
                        return Ok(None);
                    }
                    // And if that dep is not missing, then we expect:
                    //   - We're on the second #compute call for key1
                    assert_eq!(num_calls_for_key, 2);
                    //   - The state for key2 should have been eligible for GC. This is because
                    //     the node for key2 must have been fully computed, meaning its compute
                    //     state is no longer needed, and so ParallelEvaluator ought to have made
                    //     it eligible for GC.
                    let weak = state_for_key2_ref.lock().clone();
                    await_clear(&weak);
                    Ok(Some("value1".into()))
                }
                "key2" => {
                    // And the semantics for key2 are:

                    // The state for key2 is expected to be the second one created.
                    assert_eq!(state.instance_count, 2);
                    *state_for_key2_ref.lock() = Arc::downgrade(&state);
                    // And key2 declares a dep on key3,
                    if env.get_value(T("key3"))?.is_none() {
                        // (And that dep is expected to be missing on the initial #compute call
                        // for key2)
                        assert_eq!(num_calls_for_key, 1);
                        return Ok(None);
                    }
                    // And if that dep is not missing, then we expect the same sort of things we
                    // expected for key1 in this situation.
                    assert_eq!(num_calls_for_key, 2);
                    let weak = state_for_key3_ref.lock().clone();
                    await_clear(&weak);
                    Ok(Some("value2".into()))
                }
                "key3" => {
                    // And the semantics for key3 are:

                    // The state for key3 is expected to be the third one created.
                    assert_eq!(state.instance_count, 3);
                    *state_for_key3_ref.lock() = Arc::downgrade(&state);
                    // And key3 declares no deps.
                    Ok(Some("value3".into()))
                }
                _ => panic!("IllegalStateException"),
            }
        })
    };
    // Then, when we evaluate key1,
    let r = ev.evaluate(&[k("key1")], &ctx(true, 200)).unwrap();
    // It successfully produces the value we expect, confirming all our other expectations about
    // the compute states were correct.
    assert_eq!(*r.get(&T("key1")).unwrap(), "value1");
}

// PORT: Blaze only. `skyKeyComputeState` for the blocking engine: each function runs once and
// gets its dep's value at its request, by which time the dep has committed and its state is
// gone; the states are made in the order the keys are computed, one per key.
#[test]
fn sky_key_compute_state_in_one_run() {
    let global_state_instance_counter = Arc::new(AtomicUsize::new(0));
    let num_calls: Arc<Mutex<HashMap<&'static str, usize>>> = Arc::default();
    let state_refs: Arc<Mutex<HashMap<&'static str, Weak<CountedState>>>> = Arc::default();
    let ev = {
        let state_refs = state_refs.clone();
        evaluator_with(move |t, env| {
            let state = env.get_state(counted_state(&global_state_instance_counter));
            let usage_count = state.usage_count.fetch_add(1, Ordering::SeqCst) + 1;
            assert_eq!(count_call(&num_calls, t), 1);
            assert_eq!(usage_count, 1);
            state_refs.lock().insert(t.0, Arc::downgrade(&state));
            let (instance_count, dep, value) = match t.0 {
                "key1" => (1, Some("key2"), "value1"),
                "key2" => (2, Some("key3"), "value2"),
                "key3" => (3, None, "value3"),
                _ => panic!("IllegalStateException"),
            };
            assert_eq!(state.instance_count, instance_count);
            if let Some(dep) = dep {
                assert!(env.get_value(T(dep))?.is_some());
                // The dep has committed: its state was dropped, and its function has returned.
                let weak = state_refs.lock()[dep].clone();
                await_clear(&weak);
                // This function's own state is still stored.
                assert!(Arc::ptr_eq(
                    &state,
                    &env.get_state(counted_state(&global_state_instance_counter))
                ));
            }
            Ok(Some(value.into()))
        })
    };
    let r = ev.evaluate(&[k("key1")], &ctx(true, 200)).unwrap();
    assert_eq!(*r.get(&T("key1")).unwrap(), "value1");
    let weak = state_refs.lock()["key1"].clone();
    await_clear(&weak);
}

// Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:3110 ParallelEvaluatorTest.skyKeyComputeState_noKeepGoingWithAnError
/// Test for SkyKeyComputeState in the situation of an error for one node causing normal
/// evaluation to fail-fast, but when there are SkyKeyComputeState instances for other inflight
/// nodes.
#[test]
fn sky_key_compute_state_no_keep_going_with_an_error() {
    // When we have 3 nodes: key1, key2, key3.
    // (with dependency graph key1 -> key2; key3, to be declared later in this test)
    // (and we'll be evaluating key1 & key3 in parallel later in this test)
    struct State;
    impl SkyKeyComputeState for State {}

    // And a SkyFunction for these nodes,
    let state_for_key1_ref: Arc<Mutex<Weak<State>>> = Arc::default();
    let state_for_key3_ref: Arc<Mutex<Weak<State>>> = Arc::default();
    let key3_sleeping_latch = Latch::new(1);
    let on_normal_evaluation = Arc::new(AtomicBool::new(true));
    // Whose #compute is such that
    let ev = evaluator_with(move |t, env| {
        if on_normal_evaluation.load(Ordering::SeqCst) {
            // When we're on the normal evaluation:

            let state = env.get_state(|| State);
            match t.0 {
                "key1" => {
                    // For key1:

                    *state_for_key1_ref.lock() = Arc::downgrade(&state);
                    // We declare a dep on key.
                    return Ok(env.get_value(T("key2"))?.map(|v| (*v).clone()));
                }
                "key2" => {
                    // For key2:

                    // We wait for the thread computing key3 to be sleeping
                    key3_sleeping_latch.wait("key3 did not start");
                    // And then we throw an error, which will fail the normal evaluation and
                    // trigger error bubbling.
                    on_normal_evaluation.store(false, Ordering::SeqCst);
                    return Err(SkyFunctionException::persistent(SomeErrorException(
                        "normal evaluation".into(),
                    ))
                    .into());
                }
                "key3" => {
                    // For key3:

                    *state_for_key3_ref.lock() = Arc::downgrade(&state);
                    key3_sleeping_latch.count_down();
                    // We sleep forever. (To be interrupted by ParallelEvaluator when the normal
                    // evaluation fails).
                    java_sleep(Duration::from_secs(u64::from(u32::MAX)))?;
                }
                _ => {}
            }
            panic!("IllegalStateException");
        } else {
            // When we're in error bubbling:

            // The states for the nodes from normal evaluation should have been eligible for GC.
            // This is because ParallelEvaluator ought to have them eligible for GC before
            // starting error bubbling.
            let weak1 = state_for_key1_ref.lock().clone();
            await_clear(&weak1);
            let weak3 = state_for_key3_ref.lock().clone();
            await_clear(&weak3);

            // We bubble up a unique error message.
            Err(SkyFunctionException::persistent(SomeErrorException(format!(
                "error bubbling for {}",
                t.0
            )))
            .into())
        }
    });
    // Then, when we do a nokeep_going evaluation of key1 and key3 in parallel,
    let r = ev
        .evaluate(&[k("key1"), k("key3")], &ctx(false, 200))
        .unwrap();
    // The evaluation fails (as expected),
    let error = r.get_error(&k("key1")).expect("an error entry for key1");
    // And the error message for key1 is from error bubbling,
    assert_eq!(exception_message(error), "error bubbling for key1");
    // Confirming that all our other expectations about the compute states were correct.
}

/// The receiver of `skyKeyComputeState_unnecessaryTemporaryStateDropperReceiver`: it keeps the
/// dropper (for use during the evaluation) and drops everything when the evaluation is done.
#[derive(Default)]
struct KeepingDropperReceiver {
    dropper_ref: Mutex<Option<Arc<dyn UnnecessaryTemporaryStateDropper>>>,
}
impl KeepingDropperReceiver {
    fn dropper(&self) -> Arc<dyn UnnecessaryTemporaryStateDropper> {
        self.dropper_ref
            .lock()
            .clone()
            .expect("the evaluation started")
    }
}
impl UnnecessaryTemporaryStateDropperReceiver for KeepingDropperReceiver {
    fn on_evaluation_started(&self, dropper: Arc<dyn UnnecessaryTemporaryStateDropper>) {
        // Captures the UnnecessaryTemporaryStateDropper (for our use intra-evaluation)
        *self.dropper_ref.lock() = Some(dropper);
    }
    fn on_evaluation_finished(&self) {
        // And then drops everything when the evaluation is done.
        self.dropper().drop_state();
    }
}

/// A state of the dropper tests: its place in the order of creation; its `close` is counted.
struct ClosedState {
    instance_count: usize,
    global_state_cleanup_counter: Arc<AtomicUsize>,
}
impl SkyKeyComputeState for ClosedState {
    fn close(&self) {
        self.global_state_cleanup_counter
            .fetch_add(1, Ordering::SeqCst);
    }
}

fn closed_state(
    instances: &Arc<AtomicUsize>,
    cleanups: &Arc<AtomicUsize>,
) -> impl FnOnce() -> ClosedState + use<> {
    let (instances, cleanups) = (instances.clone(), cleanups.clone());
    move || ClosedState {
        instance_count: instances.fetch_add(1, Ordering::SeqCst) + 1,
        global_state_cleanup_counter: cleanups,
    }
}

// Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:3186 ParallelEvaluatorTest.skyKeyComputeState_unnecessaryTemporaryStateDropperReceiver
/// Demonstrates we're able to drop SkyKeyCompute state intra-evaluation and post-evaluation.
#[test]
#[ignore = "stage 0b: restarts (key1's first run returns null and its second run gets a new state; here key1 runs once and holds its state while key2 runs)"]
fn sky_key_compute_state_unnecessary_temporary_state_dropper_receiver() {
    // When we have 2 nodes: key1, key2
    // (with dependency graph key1 -> key2, to be declared later in this test)
    // (and we'll be evaluating key1 later in this test)

    // And an SkyKeyComputeState implementation that tracks global instance counts and cleanup
    // call counts,
    let global_state_instance_counter = Arc::new(AtomicUsize::new(0));
    let global_state_cleanup_counter = Arc::new(AtomicUsize::new(0));
    // And an UnnecessaryTemporaryStateDropperReceiver that,
    let dropper_receiver = Arc::new(KeepingDropperReceiver::default());
    let state_for_key1_ref: Arc<Mutex<Weak<ClosedState>>> = Arc::default();

    // And a SkyFunction for these nodes,
    let ev = {
        let dropper_receiver = dropper_receiver.clone();
        let cleanups = global_state_cleanup_counter.clone();
        // Whose #compute is such that
        evaluator_with(move |t, env| {
            let state = env.get_state(closed_state(&global_state_instance_counter, &cleanups));
            match t.0 {
                "key1" => {
                    // The semantics for key1 are:

                    // We declare a dep on key2.
                    if env.get_value(T("key2"))?.is_none() {
                        // If key2 is missing, that means we're on the initial #compute call for
                        // key1, And so we expect the compute state to be the first instance
                        // ever.
                        assert_eq!(state.instance_count, 1);
                        *state_for_key1_ref.lock() = Arc::downgrade(&state);

                        Ok(None)
                    } else {
                        // But if key2 is not missing, that means we're on the subsequent
                        // #compute call for key1. That means we expect the compute state to be
                        // the third instance ever, because...
                        assert_eq!(state.instance_count, 3);

                        Ok(Some("value1".into()))
                    }
                }
                "key2" => {
                    // ... The semantics for key2 are:

                    // Drop all compute states.
                    dropper_receiver.dropper().drop_state();
                    // Confirm the old compute state for key1 was GC'd.
                    let weak = state_for_key1_ref.lock().clone();
                    await_clear(&weak);
                    // At this point, both state objects have been cleaned up.
                    assert_eq!(cleanups.load(Ordering::SeqCst), 2);
                    // Also confirm key2's compute state is the second instance ever.
                    assert_eq!(state.instance_count, 2);

                    Ok(Some("value2".into()))
                }
                _ => panic!("IllegalStateException"),
            }
        })
    };
    // We ought not need more than 1 thread for this test case.
    let ctx = EvaluationContext {
        unnecessary_temporary_state_dropper_receiver: dropper_receiver,
        ..ctx(false, 1)
    };
    // Then, when we evaluate key1,
    let r = ev.evaluate(&[k("key1")], &ctx).unwrap();
    // It successfully produces the value we expect, confirming all our other expectations about
    // the compute states were correct.
    assert_eq!(*r.get(&T("key1")).unwrap(), "value1");
    // And all state objects have been dropped, confirming the #onEvaluationFinished method was
    // called.
    assert_eq!(global_state_cleanup_counter.load(Ordering::SeqCst), 3);
}

// PORT: Blaze only. `skyKeyComputeState_unnecessaryTemporaryStateDropperReceiver` for the
// blocking engine: key1 waits for key2 holding its state; key2's drop closes both states and
// takes key1's out of the cache (key1's run is its only holder), so key1's next `get_state` makes
// a third. Committing key1 closes that one; the drop at the end finds nothing left.
#[test]
fn sky_key_compute_state_unnecessary_temporary_state_dropper_receiver_in_one_run() {
    let global_state_instance_counter = Arc::new(AtomicUsize::new(0));
    let global_state_cleanup_counter = Arc::new(AtomicUsize::new(0));
    let dropper_receiver = Arc::new(KeepingDropperReceiver::default());
    let state_for_key1_ref: Arc<Mutex<Weak<ClosedState>>> = Arc::default();
    let ev = {
        let dropper_receiver = dropper_receiver.clone();
        let cleanups = global_state_cleanup_counter.clone();
        let state_for_key1_ref = state_for_key1_ref.clone();
        evaluator_with(move |t, env| {
            let new_state = || closed_state(&global_state_instance_counter, &cleanups);
            let state = env.get_state(new_state());
            match t.0 {
                "key1" => {
                    assert_eq!(state.instance_count, 1);
                    *state_for_key1_ref.lock() = Arc::downgrade(&state);
                    assert!(env.get_value(T("key2"))?.is_some());
                    // The drop closed both states and let go of this one.
                    assert_eq!(cleanups.load(Ordering::SeqCst), 2);
                    assert_eq!(Arc::strong_count(&state), 1);
                    assert_eq!(state.instance_count, 1);
                    assert_eq!(env.get_state(new_state()).instance_count, 3);
                    Ok(Some("value1".into()))
                }
                "key2" => {
                    dropper_receiver.dropper().drop_state();
                    assert_eq!(cleanups.load(Ordering::SeqCst), 2);
                    assert_eq!(state_for_key1_ref.lock().strong_count(), 1);
                    assert_eq!(state.instance_count, 2);
                    Ok(Some("value2".into()))
                }
                _ => panic!("IllegalStateException"),
            }
        })
    };
    let ctx = EvaluationContext {
        unnecessary_temporary_state_dropper_receiver: dropper_receiver,
        ..ctx(false, 1)
    };
    let r = ev.evaluate(&[k("key1")], &ctx).unwrap();
    assert_eq!(*r.get(&T("key1")).unwrap(), "value1");
    assert_eq!(global_state_cleanup_counter.load(Ordering::SeqCst), 3);
    let weak = state_for_key1_ref.lock().clone();
    await_clear(&weak);
}

#[derive(Default)]
struct StateA {
    touched: AtomicBool,
}
impl SkyKeyComputeState for StateA {}

#[derive(Default)]
struct StateB {
    touched: AtomicBool,
}
impl SkyKeyComputeState for StateB {}

// Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:3302 ParallelEvaluatorTest.classToInstanceMapSkyKeyComputeState
/// Test for the basic functionality of ClassToInstanceMapSkyKeyComputeState, demonstrating that
/// it can hold state associated with different classes and those states are independent.
///
/// PORT: Java's `@TestParameter boolean touchStateA, touchStateB`: the four cases in a loop.
#[test]
#[ignore = "stage 0b: restarts (key1's first run returns null and its second run reads the states; here key1 runs once)"]
fn class_to_instance_map_sky_key_compute_state() {
    for touch_state_a in [false, true] {
        for touch_state_b in [false, true] {
            let num_calls: Arc<Mutex<HashMap<&'static str, usize>>> = Arc::default();
            let ev = evaluator_with(move |t, env| {
                let num_calls_for_key = count_call(&num_calls, t);
                match t.0 {
                    "key1" => {
                        if num_calls_for_key == 1 {
                            if touch_state_a {
                                env.get_state(ClassToInstanceMapSkyKeyComputeState::new)
                                    .get_instance(StateA::default)
                                    .touched
                                    .store(true, Ordering::SeqCst);
                            }
                            if touch_state_b {
                                env.get_state(ClassToInstanceMapSkyKeyComputeState::new)
                                    .get_instance(StateB::default)
                                    .touched
                                    .store(true, Ordering::SeqCst);
                            }
                            assert!(env.get_value(T("key2"))?.is_none());
                            return Ok(None);
                        }
                        assert_eq!(
                            env.get_state(ClassToInstanceMapSkyKeyComputeState::new)
                                .get_instance(StateA::default)
                                .touched
                                .load(Ordering::SeqCst),
                            touch_state_a
                        );
                        assert_eq!(
                            env.get_state(ClassToInstanceMapSkyKeyComputeState::new)
                                .get_instance(StateB::default)
                                .touched
                                .load(Ordering::SeqCst),
                            touch_state_b
                        );
                        let value = env.get_value(T("key2"))?;
                        assert_eq!(value.as_deref().map(String::as_str), Some("value"));
                        Ok(value.map(|v| (*v).clone()))
                    }
                    "key2" => Ok(Some("value".into())),
                    _ => panic!("IllegalStateException"),
                }
            });
            let r = ev.evaluate(&[k("key1")], &ctx(true, 200)).unwrap();
            assert_eq!(*r.get(&T("key1")).unwrap(), "value");
        }
    }
}

// PORT: Blaze only. `classToInstanceMapSkyKeyComputeState` for the blocking engine: the states
// are touched before key1 requests key2 and read after, in its one run, from the map
// `get_state` keeps for key1; each type has its own state.
#[test]
fn class_to_instance_map_sky_key_compute_state_in_one_run() {
    for touch_state_a in [false, true] {
        for touch_state_b in [false, true] {
            let ev = evaluator_with(move |t, env| match t.0 {
                "key1" => {
                    if touch_state_a {
                        env.get_state(ClassToInstanceMapSkyKeyComputeState::new)
                            .get_instance(StateA::default)
                            .touched
                            .store(true, Ordering::SeqCst);
                    }
                    if touch_state_b {
                        env.get_state(ClassToInstanceMapSkyKeyComputeState::new)
                            .get_instance(StateB::default)
                            .touched
                            .store(true, Ordering::SeqCst);
                    }
                    let value = env.get_value(T("key2"))?;
                    assert_eq!(value.as_deref().map(String::as_str), Some("value"));
                    let map = env.get_state(ClassToInstanceMapSkyKeyComputeState::new);
                    assert_eq!(
                        map.get_instance(StateA::default)
                            .touched
                            .load(Ordering::SeqCst),
                        touch_state_a
                    );
                    assert_eq!(
                        map.get_instance(StateB::default)
                            .touched
                            .load(Ordering::SeqCst),
                        touch_state_b
                    );
                    assert!(Arc::ptr_eq(
                        &map.get_instance(StateA::default),
                        &map.get_instance(StateA::default)
                    ));
                    Ok(value.map(|v| (*v).clone()))
                }
                "key2" => Ok(Some("value".into())),
                _ => panic!("IllegalStateException"),
            });
            let r = ev.evaluate(&[k("key1")], &ctx(true, 200)).unwrap();
            assert_eq!(*r.get(&T("key1")).unwrap(), "value");
        }
    }
}

// PORT: Blaze only. A state is dropped when its function throws (AbstractParallelEvaluator.java:480):
// with keep_going the error commits and the state is closed.
#[test]
fn sky_key_compute_state_is_closed_when_the_function_throws() {
    let cleanups = Arc::new(AtomicUsize::new(0));
    let ev = {
        let cleanups = cleanups.clone();
        let instances = Arc::new(AtomicUsize::new(0));
        evaluator_with(move |_t, env| {
            env.get_state(closed_state(&instances, &cleanups));
            Err(SkyFunctionException::persistent(SomeErrorException("bad".into())).into())
        })
    };
    let r = ev.evaluate(&[k("top")], &ctx(true, 2)).unwrap();
    assert_eq!(exception_message(r.get_error(&k("top")).unwrap()), "bad");
    assert_eq!(cleanups.load(Ordering::SeqCst), 1);
}

// ---------------------------------------------------------------------------------------------
// Partial reevaluation.

use crate::partial_reevaluation_mailbox::{Kind as MailKind, Mail, PartialReevaluationMailbox};

/// Java: `SkyFunctionExceptionForTest(message)`, a persistent `SomeErrorException`.
// Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:3101 ParallelEvaluatorTest.SkyFunctionExceptionForTest
fn sky_function_exception_for_test(message: &str) -> ComputeError {
    SkyFunctionException::persistent(SomeErrorException(message.into())).into()
}

/// A key of the hermetic function `PARTIAL_REEVALUATION`, which opts into partial reevaluation.
// Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:3359 ParallelEvaluatorTest.PartialReevaluationKey
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct PartialReevaluationKey(&'static str);

impl Key for PartialReevaluationKey {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("PARTIAL_REEVALUATION");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
    const SUPPORTS_PARTIAL_REEVALUATION: bool = true;
}

/// An evaluator whose `PARTIAL_REEVALUATION` function runs `f` (Java:
/// `tester.putSkyFunction(PartialReevaluationKey.FUNCTION_NAME, f)`).
fn partial_reevaluation_evaluator(
    f: impl Fn(&PartialReevaluationKey, &mut Environment<'_>) -> ComputeResultT + Send + Sync + 'static,
) -> Evaluator {
    EvaluatorBuilder::new()
        .function(
            PartialReevaluationKey::FUNCTION,
            move |key: &SkyKey, env: &mut Environment<'_>| {
                let key = key
                    .downcast::<PartialReevaluationKey>()
                    .expect("PartialReevaluationKey");
                Ok(f(key, env)?.map(|v| Arc::new(v) as SkyValue))
            },
        )
        .build()
}

/// Java: `PartialReevaluationMailbox.from(env.getState(ClassToInstanceMapSkyKeyComputeState::new))`.
fn mailbox_of(env: &Environment<'_>) -> Arc<PartialReevaluationMailbox> {
    PartialReevaluationMailbox::from(&env.get_state(ClassToInstanceMapSkyKeyComputeState::new))
}

/// A value as a plain string, for comparisons (Java: `StringValue.of(...)`).
fn string_of(value: Option<Arc<String>>) -> Option<String> {
    value.map(|v| (*v).clone())
}

/// Java: `TestUtils.WAIT_TIMEOUT_SECONDS` awaits that must succeed.
fn await_latch(latch: &Latch, what: &str) {
    latch.wait(what);
}

/// Asserts the key1 evaluation that holds it is the only one in flight when it ends (Java:
/// `finally { assertThat(key1EvaluationsInflight.decrementAndGet()).isEqualTo(0); }`).
struct InflightGuard(Arc<AtomicUsize>);

impl InflightGuard {
    fn enter(inflight: &Arc<AtomicUsize>) -> Self {
        assert_eq!(inflight.fetch_add(1, Ordering::SeqCst) + 1, 1);
        InflightGuard(inflight.clone())
    }
}

impl Drop for InflightGuard {
    fn drop(&mut self) {
        let left = self.0.fetch_sub(1, Ordering::SeqCst) - 1;
        if !std::thread::panicking() {
            assert_eq!(left, 0);
        }
    }
}

/// A bundle of lookup results that can be read as if it were one.
// Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:3381 ParallelEvaluatorTest.DelegatingSkyframeLookupResult
struct DelegatingSkyframeLookupResult {
    results_by_key: HashMap<SkyKey, Arc<SkyframeLookupResult>>,
}

impl DelegatingSkyframeLookupResult {
    /// Makes `get_values_and_exceptions` calls in batches as `request_batches` describes and
    /// bundles their results. The string is split first by ';' into an order-sensitive sequence
    /// of batches, then by ',' into an order-insensitive collection of keys.
    // Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:3393 ParallelEvaluatorTest.DelegatingSkyframeLookupResult.fromRequestBatches
    fn from_request_batches(
        request_batches: &str,
        env: &mut Environment<'_>,
        keys: &[&PartialReevaluationKey],
    ) -> Result<Self, Interrupted> {
        let keys_by_arg: HashMap<&str, SkyKey> =
            keys.iter().map(|k| (k.0, SkyKey::new(**k))).collect();
        let mut results_by_key = HashMap::new();
        for batch in request_batches.split(';') {
            let batch_keys: Vec<&str> = batch.split(',').collect();
            let request: Vec<SkyKey> = batch_keys.iter().map(|k| keys_by_arg[*k].clone()).collect();
            let result = Arc::new(env.get_values_and_exceptions(&request)?);
            for batch_key in batch_keys {
                let earlier = results_by_key.insert(keys_by_arg[batch_key].clone(), result.clone());
                assert!(earlier.is_none(), "{batch_key} requested twice");
            }
        }
        assert_eq!(results_by_key.len(), keys.len());
        Ok(DelegatingSkyframeLookupResult { results_by_key })
    }

    fn get(&self, key: &PartialReevaluationKey) -> Option<Arc<String>> {
        self.results_by_key[&SkyKey::new(*key)].get_typed(key)
    }
}

// Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:3442 ParallelEvaluatorTest.partialReevaluationOneButNotAllDeps
/// PORT: Java's `@TestParameter` values run in a loop.
#[test]
#[ignore = "stage 0b: partial reevaluation in the evaluator (key1 runs again as each dep completes; here a function runs once)"]
fn partial_reevaluation_one_but_not_all_deps() {
    for request_batches in ["key2,key3", "key2;key3", "key3;key2"] {
        // The parameterization of this test ensures that the partial reevaluation implementation
        // is insensitive to dep grouping.

        // This test illustrates the basic functionality of partial reevaluation: that a
        // function opting into partial reevaluation can be resumed when one, but not all, of its
        // previously requested-and-not-already-evaluated dependencies finishes evaluation.

        // Graph structure:
        // * key1 depends on key2 and key3

        // Evaluation behavior:
        // * key3 will not finish evaluating until key1 has been restarted with the result of key2

        let key1 = PartialReevaluationKey("key1");
        let key2 = PartialReevaluationKey("key2");
        let key3 = PartialReevaluationKey("key3");
        let key1_evaluation_count = Arc::new(AtomicUsize::new(0));
        let key1_observes_the_value_of_key2 = Latch::new(1);
        let f = {
            let key1_evaluation_count = key1_evaluation_count.clone();
            move |sky_key: &PartialReevaluationKey, env: &mut Environment<'_>| -> ComputeResultT {
                let mailbox = mailbox_of(env);
                let mail = mailbox.get_mail();
                assert_eq!(mailbox.get_mail().kind(), MailKind::Empty);

                if *sky_key == key1 {
                    let c = key1_evaluation_count.fetch_add(1, Ordering::SeqCst) + 1;
                    let result = DelegatingSkyframeLookupResult::from_request_batches(
                        request_batches,
                        env,
                        &[&key2, &key3],
                    )?;
                    if c == 1 {
                        assert_eq!(mail.kind(), MailKind::FreshlyInitialized);
                        assert_eq!(string_of(result.get(&key2)), None);
                        assert_eq!(string_of(result.get(&key3)), None);
                        return Ok(None);
                    }
                    if c == 2 {
                        assert_eq!(mail.kind(), MailKind::Causes);
                        assert_eq!(mail.causes().signaled_deps(), &[SkyKey::new(key2)]);
                        assert_eq!(string_of(result.get(&key2)), Some("val2".into()));
                        assert_eq!(string_of(result.get(&key3)), None);
                        key1_observes_the_value_of_key2.count_down();
                        return Ok(None);
                    }
                    assert_eq!(c, 3);
                    assert_eq!(mail.kind(), MailKind::Causes);
                    assert_eq!(mail.causes().signaled_deps(), &[SkyKey::new(key3)]);
                    assert_eq!(string_of(result.get(&key2)), Some("val2".into()));
                    assert_eq!(string_of(result.get(&key3)), Some("val3".into()));
                    return Ok(Some("val1".into()));
                }
                if *sky_key == key2 {
                    assert_eq!(mail.kind(), MailKind::FreshlyInitialized);
                    return Ok(Some("val2".into()));
                }
                assert_eq!(*sky_key, key3);
                assert_eq!(mail.kind(), MailKind::FreshlyInitialized);
                await_latch(
                    &key1_observes_the_value_of_key2,
                    "key1 did not observe key2",
                );
                Ok(Some("val3".into()))
            }
        };
        let ev = partial_reevaluation_evaluator(f);
        let r = ev.evaluate(&[SkyKey::new(key1)], &ctx(true, 200)).unwrap();
        assert_eq!(string_of(r.get(&key1)), Some("val1".into()));
        assert_eq!(key1_evaluation_count.load(Ordering::SeqCst), 3);
    }
}

/// The counters and latches of `partialReevaluationOneDuringAReevaluation` and
/// `partialReevaluationErrorDuringReevaluation`, and the functions of key2 to key5, which the two
/// tests share.
struct FourDepsTest {
    key1_evaluation_count: Arc<AtomicUsize>,
    key5_evaluation_count: Arc<AtomicUsize>,
    key1_evaluations_inflight: Arc<AtomicUsize>,
    key1_observes_the_value_of_key2: Arc<Latch>,
    key5_observes_the_absence_of_key3: Arc<Latch>,
    key1_observes_the_value_of_key3: Arc<Latch>,
    key3_signaled_its_parents: Arc<Latch>,
}

impl FourDepsTest {
    fn new() -> Self {
        FourDepsTest {
            key1_evaluation_count: Arc::new(AtomicUsize::new(0)),
            key5_evaluation_count: Arc::new(AtomicUsize::new(0)),
            key1_evaluations_inflight: Arc::new(AtomicUsize::new(0)),
            key1_observes_the_value_of_key2: Latch::new(1),
            key5_observes_the_absence_of_key3: Latch::new(1),
            key1_observes_the_value_of_key3: Latch::new(1),
            key3_signaled_its_parents: Latch::new(1),
        }
    }

    /// key2 to key5 of both tests.
    fn other_keys(
        &self,
        sky_key: &PartialReevaluationKey,
        mail: &Mail,
        env: &mut Environment<'_>,
    ) -> ComputeResultT {
        match sky_key.0 {
            "key2" => {
                assert_eq!(mail.kind(), MailKind::FreshlyInitialized);
                Ok(Some("val2".into()))
            }
            "key3" => {
                assert_eq!(mail.kind(), MailKind::FreshlyInitialized);
                await_latch(
                    &self.key1_observes_the_value_of_key2,
                    "key1 did not observe key2",
                );
                await_latch(&self.key5_observes_the_absence_of_key3, "key5 did not run");
                Ok(Some("val3".into()))
            }
            "key4" => {
                assert_eq!(mail.kind(), MailKind::FreshlyInitialized);
                await_latch(
                    &self.key1_observes_the_value_of_key3,
                    "key1 did not observe key3",
                );
                Ok(Some("val4".into()))
            }
            _ => {
                assert_eq!(sky_key.0, "key5");
                let key3 = PartialReevaluationKey("key3");
                let c = self.key5_evaluation_count.fetch_add(1, Ordering::SeqCst) + 1;
                if c == 1 {
                    assert_eq!(mail.kind(), MailKind::FreshlyInitialized);
                    let value = env.get_value(key3)?;
                    assert_eq!(string_of(value), None);
                    self.key5_observes_the_absence_of_key3.count_down();
                    return Ok(None);
                }
                assert_eq!(c, 2);
                assert_eq!(mail.kind(), MailKind::Causes);
                assert_eq!(mail.causes().signaled_deps(), &[SkyKey::new(key3)]);
                let value = env.get_value(key3)?;
                assert_eq!(string_of(value), Some("val3".into()));
                self.key3_signaled_its_parents.count_down();
                Ok(Some("val5".into()))
            }
        }
    }
}

// Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:3517 ParallelEvaluatorTest.partialReevaluationOneDuringAReevaluation
/// PORT: Java's `@TestParameter` values run in a loop.
#[test]
#[ignore = "stage 0b: partial reevaluation in the evaluator (key1 runs again as each dep completes; here a function runs once)"]
fn partial_reevaluation_one_during_a_reevaluation() {
    for request_batches in [
        "key2,key3,key4",
        "key2,key3;key4",
        "key2;key3,key4",
        "key2;key3;key4",
        // permute (2,3):
        "key3;key2,key4",
        "key3;key2;key4",
        // permute (2,4):
        "key4,key3;key2",
        "key4;key3,key2",
        "key4;key3;key2",
        // permute (3,4):
        "key2,key4;key3",
        "key2;key4;key3",
        // permute (2,3,4):
        "key4;key2;key3",
    ] {
        // The parameterization of this test ensures that the partial reevaluation implementation
        // is insensitive to dep grouping.

        // This test illustrates another bit of partial reevaluation functionality: when a partial
        // reevaluation is currently underway, and when another one of its previously
        // requested-and-not-already-evaluated dependencies finishes evaluation (but not all of
        // them), another partial reevaluation will run when the current one finishes.

        // Graph structure:
        // * key1 depends on key2, key3, and key4
        // * key5 depends on key3 (it's here only to detect when key3 signals its parents)

        // Evaluation behavior:
        // * key4 will not finish evaluating until key1 has been restarted with the result of key3
        // * key1's partial reevaluation observing key2 does not finish until key3 has signaled
        //   its parents (i.e. key1 and key5)
        // * key3 will not finish evaluating until key1 has been restarted with the result of key2

        let key1 = PartialReevaluationKey("key1");
        let key2 = PartialReevaluationKey("key2");
        let key3 = PartialReevaluationKey("key3");
        let key4 = PartialReevaluationKey("key4");
        let key5 = PartialReevaluationKey("key5");
        let t = Arc::new(FourDepsTest::new());
        let f = {
            let t = t.clone();
            move |sky_key: &PartialReevaluationKey, env: &mut Environment<'_>| -> ComputeResultT {
                let mail = mailbox_of(env).get_mail();
                if *sky_key != key1 {
                    return t.other_keys(sky_key, &mail, env);
                }
                let _inflight = InflightGuard::enter(&t.key1_evaluations_inflight);
                let c = t.key1_evaluation_count.fetch_add(1, Ordering::SeqCst) + 1;
                let result = DelegatingSkyframeLookupResult::from_request_batches(
                    request_batches,
                    env,
                    &[&key2, &key3, &key4],
                )?;
                if c == 1 {
                    assert_eq!(mail.kind(), MailKind::FreshlyInitialized);
                    assert_eq!(string_of(result.get(&key2)), None);
                    assert_eq!(string_of(result.get(&key3)), None);
                    assert_eq!(string_of(result.get(&key4)), None);
                    return Ok(None);
                }
                if c == 2 {
                    assert_eq!(mail.kind(), MailKind::Causes);
                    assert_eq!(mail.causes().signaled_deps(), &[SkyKey::new(key2)]);
                    assert_eq!(string_of(result.get(&key2)), Some("val2".into()));
                    assert_eq!(string_of(result.get(&key3)), None);
                    assert_eq!(string_of(result.get(&key4)), None);
                    t.key1_observes_the_value_of_key2.count_down();
                    await_latch(
                        &t.key3_signaled_its_parents,
                        "key3 did not signal its parents",
                    );
                    return Ok(None);
                }
                if c == 3 {
                    assert_eq!(mail.kind(), MailKind::Causes);
                    assert_eq!(mail.causes().signaled_deps(), &[SkyKey::new(key3)]);
                    assert_eq!(string_of(result.get(&key2)), Some("val2".into()));
                    assert_eq!(string_of(result.get(&key3)), Some("val3".into()));
                    assert_eq!(string_of(result.get(&key4)), None);
                    t.key1_observes_the_value_of_key3.count_down();
                    return Ok(None);
                }
                assert_eq!(c, 4);
                assert_eq!(mail.kind(), MailKind::Causes);
                assert_eq!(mail.causes().signaled_deps(), &[SkyKey::new(key4)]);
                assert_eq!(string_of(result.get(&key2)), Some("val2".into()));
                assert_eq!(string_of(result.get(&key3)), Some("val3".into()));
                assert_eq!(string_of(result.get(&key4)), Some("val4".into()));
                Ok(Some("val1".into()))
            }
        };
        let ev = partial_reevaluation_evaluator(f);
        let result_values = ev
            .evaluate(&[SkyKey::new(key1), SkyKey::new(key5)], &ctx(true, 200))
            .unwrap();
        assert_eq!(string_of(result_values.get(&key1)), Some("val1".into()));
        assert_eq!(string_of(result_values.get(&key5)), Some("val5".into()));
        assert_eq!(t.key1_evaluations_inflight.load(Ordering::SeqCst), 0);
        assert_eq!(t.key1_evaluation_count.load(Ordering::SeqCst), 4);
    }
}

// Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:3676 ParallelEvaluatorTest.partialReevaluationErrorDuringReevaluation
/// PORT: Java's `@TestParameter` values run in a loop.
#[test]
#[ignore = "stage 0b: partial reevaluation in the evaluator (key1 runs again as each dep completes; here a function runs once)"]
fn partial_reevaluation_error_during_reevaluation() {
    for keep_going in [false, true] {
        // This test illustrates how the partial reevaluation implementation handles the case in
        // which a SkyFunction throws an error during a partial reevaluation: the error is ignored
        // if the partially-reevaluated node has not yet been fully signaled. This maintains the
        // invariant that nodes are not committed with a value or error while they have deps
        // which may signal them.

        // Note that Skyframe policy encourages SkyFunction behavior such as this: SkyFunction
        // implementations should eagerly throw errors even when not all their deps are done, to
        // better support error contextualization during no-keep_going builds.

        // Graph structure:
        // * key1 depends on key2, key3, and key4
        // * key5 depends on key3 (it's here only to detect when key3 signals its parents)

        // Evaluation behavior:
        // * key4 will not finish evaluating until key1 has been restarted with the result of key3
        // * key1's partial reevaluation observing key2 does not finish until key3 has signaled
        //   its parents (i.e. key1 and key5)
        // * key3 will not finish evaluating until key1 has been restarted with the result of key2

        let key1 = PartialReevaluationKey("key1");
        let key2 = PartialReevaluationKey("key2");
        let key3 = PartialReevaluationKey("key3");
        let key4 = PartialReevaluationKey("key4");
        let key5 = PartialReevaluationKey("key5");
        let t = Arc::new(FourDepsTest::new());
        let f = {
            let t = t.clone();
            move |sky_key: &PartialReevaluationKey, env: &mut Environment<'_>| -> ComputeResultT {
                let mail = mailbox_of(env).get_mail();
                if *sky_key != key1 {
                    return t.other_keys(sky_key, &mail, env);
                }
                let _inflight = InflightGuard::enter(&t.key1_evaluations_inflight);
                let c = t.key1_evaluation_count.fetch_add(1, Ordering::SeqCst) + 1;
                let deps = [SkyKey::new(key2), SkyKey::new(key3), SkyKey::new(key4)];
                let result = env.get_values_and_exceptions(&deps)?;
                if c == 1 {
                    assert_eq!(mail.kind(), MailKind::FreshlyInitialized);
                    assert_eq!(string_of(result.get_typed(&key2)), None);
                    assert_eq!(string_of(result.get_typed(&key3)), None);
                    assert_eq!(string_of(result.get_typed(&key4)), None);
                    return Ok(None);
                }
                if c == 2 {
                    assert_eq!(mail.kind(), MailKind::Causes);
                    assert_eq!(mail.causes().signaled_deps(), &[SkyKey::new(key2)]);
                    assert_eq!(string_of(result.get_typed(&key2)), Some("val2".into()));
                    assert_eq!(string_of(result.get_typed(&key3)), None);
                    assert_eq!(string_of(result.get_typed(&key4)), None);
                    t.key1_observes_the_value_of_key2.count_down();
                    await_latch(
                        &t.key3_signaled_its_parents,
                        "key3 did not signal its parents",
                    );
                    return Err(sky_function_exception_for_test(
                        "Error thrown during partial reevaluation (1)",
                    ));
                }
                if c == 3 {
                    // The Skyframe stateCache invalidates its entry for a node when it throws an
                    // error:
                    assert_eq!(mail.kind(), MailKind::FreshlyInitialized);
                    assert_eq!(string_of(result.get_typed(&key2)), Some("val2".into()));
                    assert_eq!(string_of(result.get_typed(&key3)), Some("val3".into()));
                    assert_eq!(string_of(result.get_typed(&key4)), None);
                    t.key1_observes_the_value_of_key3.count_down();
                    return Err(sky_function_exception_for_test(
                        "Error thrown during partial reevaluation (2)",
                    ));
                }
                assert_eq!(c, 4);
                assert_eq!(mail.kind(), MailKind::FreshlyInitialized);
                assert_eq!(string_of(result.get_typed(&key2)), Some("val2".into()));
                assert_eq!(string_of(result.get_typed(&key3)), Some("val3".into()));
                assert_eq!(string_of(result.get_typed(&key4)), Some("val4".into()));
                Err(sky_function_exception_for_test(
                    "Error thrown during final full evaluation",
                ))
            }
        };
        let ev = partial_reevaluation_evaluator(f);
        let result_values = ev
            .evaluate(
                &[SkyKey::new(key1), SkyKey::new(key5)],
                &ctx(keep_going, 200),
            )
            .unwrap();
        let error = result_values
            .get_error(&SkyKey::new(key1))
            .expect("an error for key1");
        assert!(
            error
                .get_exception()
                .is_some_and(|e| e.downcast_ref::<SomeErrorException>().is_some())
        );

        // key4's signal to key1 races with key1's readiness check after completing with an error
        // during partial reevaluation 2. If the signal wins, then key1 should be allowed to
        // complete, because it has no outstanding signals. If the signal loses, then key1 will
        // reevaluate one last time.
        assert!(
            [
                "Error thrown during partial reevaluation (2)",
                "Error thrown during final full evaluation"
            ]
            .contains(&exception_message(error).as_str()),
            "{}",
            exception_message(error)
        );
        if keep_going {
            assert_eq!(string_of(result_values.get(&key5)), Some("val5".into()));
        }
        assert_eq!(t.key1_evaluations_inflight.load(Ordering::SeqCst), 0);
        assert!([3, 4].contains(&t.key1_evaluation_count.load(Ordering::SeqCst)));
    }
}

// Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:3829 ParallelEvaluatorTest.partialReevaluationOneErrorButNotAllDeps
/// PORT: Java's `@TestParameter` values run in a loop.
#[test]
#[ignore = "stage 0b: partial reevaluation in the evaluator (key1 runs again as each dep completes; here a function runs once)"]
fn partial_reevaluation_one_error_but_not_all_deps() {
    for keep_going in [false, true] {
        for enrich_error in [false, true] {
            // The parameterization of this test ensures that the partial reevaluation
            // implementation is insensitive to dep grouping.

            // This test illustrates partial reevaluation's handling of errors in multiple
            // contexts, with and without keepGoing, and with the error-observing function
            // enriching or recovering from the error.

            // Graph structure:
            // * key1 depends on key2 and key3

            // Evaluation behavior:
            // * key3 will not finish evaluating until key1 has been restarted with the error
            //   result of key2 (which notably will never happen in no-keepGoing because by then
            //   key2 should have interrupted evaluations)

            let key1 = PartialReevaluationKey("key1");
            let key2 = PartialReevaluationKey("key2");
            let key3 = PartialReevaluationKey("key3");
            let key1_evaluation_count = Arc::new(AtomicUsize::new(0));
            let key1_observes_the_error_of_key2 = Latch::new(1);
            let f = {
                let key1_evaluation_count = key1_evaluation_count.clone();
                move |sky_key: &PartialReevaluationKey,
                      env: &mut Environment<'_>|
                      -> ComputeResultT {
                    let mail = mailbox_of(env).get_mail();
                    if *sky_key == key1 {
                        let c = key1_evaluation_count.fetch_add(1, Ordering::SeqCst) + 1;
                        let deps = [SkyKey::new(key2), SkyKey::new(key3)];
                        let result = env.get_values_and_exceptions(&deps)?;
                        if c == 1 {
                            assert_eq!(mail.kind(), MailKind::FreshlyInitialized);
                            assert_eq!(string_of(result.get_typed(&key2)), None);
                            assert_eq!(string_of(result.get_typed(&key3)), None);
                            return Ok(None);
                        }
                        if c == 2 {
                            if keep_going {
                                assert_eq!(mail.kind(), MailKind::Causes);
                                assert_eq!(mail.causes().signaled_deps(), &[SkyKey::new(key2)]);
                            } else {
                                // The Skyframe stateCache invalidates everything when starting
                                // error bubbling:
                                assert_eq!(mail.kind(), MailKind::FreshlyInitialized);
                                assert!(env.in_error_bubbling());
                            }
                            assert!(
                                result.get_or_throw::<SomeErrorException>(&deps[0]).is_err(),
                                "key2"
                            );
                            assert_eq!(string_of(result.get_typed(&key3)), None);
                            key1_observes_the_error_of_key2.count_down();
                            if enrich_error {
                                return Err(sky_function_exception_for_test(
                                    "key1 observed key2 exception (w/o key3)",
                                ));
                            } else {
                                return Ok(None);
                            }
                        }
                        assert_eq!(c, 3);
                        if enrich_error {
                            // The Skyframe stateCache invalidates its entry for a node when it
                            // throws an error:
                            assert_eq!(mail.kind(), MailKind::FreshlyInitialized);
                        } else {
                            assert_eq!(mail.kind(), MailKind::Causes);
                            assert_eq!(mail.causes().signaled_deps(), &[SkyKey::new(key3)]);
                        }
                        assert!(keep_going);
                        assert!(
                            result.get_or_throw::<SomeErrorException>(&deps[0]).is_err(),
                            "key2"
                        );
                        assert_eq!(string_of(result.get_typed(&key3)), Some("val3".into()));
                        if enrich_error {
                            return Err(sky_function_exception_for_test(
                                "key1 observed key2 exception (w/ key3)",
                            ));
                        } else {
                            return Ok(Some("val1".into()));
                        }
                    }
                    if *sky_key == key2 {
                        assert_eq!(mail.kind(), MailKind::FreshlyInitialized);
                        return Err(sky_function_exception_for_test("key2"));
                    }
                    assert_eq!(*sky_key, key3);
                    assert_eq!(mail.kind(), MailKind::FreshlyInitialized);
                    await_latch(
                        &key1_observes_the_error_of_key2,
                        "key1 did not observe key2",
                    );
                    assert!(keep_going);
                    Ok(Some("val3".into()))
                }
            };
            let ev = partial_reevaluation_evaluator(f);
            let result = ev
                .evaluate(&[SkyKey::new(key1)], &ctx(keep_going, 200))
                .unwrap();
            let key1_error = || {
                exception_message(
                    result
                        .get_error(&SkyKey::new(key1))
                        .expect("an error for key1"),
                )
            };

            if keep_going && enrich_error {
                assert_eq!(key1_error(), "key1 observed key2 exception (w/ key3)");
            } else if keep_going {
                // !enrichError -- expect key1 to have recovered
                assert_eq!(string_of(result.get(&key1)), Some("val1".into()));
            } else if enrich_error {
                // !keepGoing -- expect key3 to have not completed
                assert_eq!(key1_error(), "key1 observed key2 exception (w/o key3)");
            } else {
                // !keepGoing && !enrichError -- expect key2's error
                assert_eq!(key1_error(), "key2");
            }

            assert_eq!(
                key1_evaluation_count.load(Ordering::SeqCst),
                if keep_going { 3 } else { 2 }
            );
        }
    }
}

// Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:3949 ParallelEvaluatorTest.partialReevaluationErrorObservedDuringReevaluation
#[test]
#[ignore = "stage 0b: partial reevaluation in the evaluator (key1 runs again as each dep completes; here a function runs once)"]
fn partial_reevaluation_error_observed_during_reevaluation() {
    // This test illustrates how the partial reevaluation implementation handles the case in
    // which a SkyFunction doing a partial reevaluation has a dep which completes with an error
    // during a no-keep_going build: that partial reevaluation ends, because
    // ParallelEvaluatorContext.signalParentsOnAbort completely ignores the value returned by
    // entry.signalDep. The node undergoing partial evaluation may or may not be chosen when
    // bubbling up the dep's error; in this test it's chosen because it's the only parent.

    // Note that the partial reevaluation implementation is *not* responsible for this behavior;
    // rather, it is due to "core" Skyframe evaluation policy. However, this test documents the
    // expected behavior of partial reevaluation implementations, in case of future changes to
    // Skyframe.

    // Graph structure:
    // * key1 depends on key2, key3, and key4

    // Evaluation behavior:
    // * key4 will not finish evaluating -- it gets interrupted by key2's error and is never
    //   resumed
    // * key3 will not finish evaluating until key1 has been restarted with the result of key2
    // * key1 only observes key2's error during error bubbling

    let key1 = PartialReevaluationKey("key1");
    let key2 = PartialReevaluationKey("key2");
    let key3 = PartialReevaluationKey("key3");
    let key4 = PartialReevaluationKey("key4");
    let key1_evaluation_count = Arc::new(AtomicUsize::new(0));
    let key4_evaluation_count = Arc::new(AtomicUsize::new(0));
    let key1_evaluations_inflight = Arc::new(AtomicUsize::new(0));
    let key1_observes_the_value_of_key2 = Latch::new(1);
    let f = {
        let key1_evaluation_count = key1_evaluation_count.clone();
        let key1_evaluations_inflight = key1_evaluations_inflight.clone();
        move |sky_key: &PartialReevaluationKey, env: &mut Environment<'_>| -> ComputeResultT {
            let mail = mailbox_of(env).get_mail();
            if *sky_key == key1 {
                let _inflight = InflightGuard::enter(&key1_evaluations_inflight);
                let c = key1_evaluation_count.fetch_add(1, Ordering::SeqCst) + 1;
                let deps = [SkyKey::new(key2), SkyKey::new(key3), SkyKey::new(key4)];
                let result = env.get_values_and_exceptions(&deps)?;
                if c == 1 {
                    assert_eq!(mail.kind(), MailKind::FreshlyInitialized);
                    assert_eq!(string_of(result.get_typed(&key2)), None);
                    assert_eq!(string_of(result.get_typed(&key3)), None);
                    assert_eq!(string_of(result.get_typed(&key4)), None);
                    return Ok(None);
                }
                if c == 2 {
                    assert_eq!(mail.kind(), MailKind::Causes);
                    assert_eq!(mail.causes().signaled_deps(), &[SkyKey::new(key2)]);
                    assert_eq!(string_of(result.get_typed(&key2)), Some("val2".into()));
                    assert_eq!(string_of(result.get_typed(&key3)), None);
                    assert_eq!(string_of(result.get_typed(&key4)), None);
                    key1_observes_the_value_of_key2.count_down();
                    return Ok(None);
                }
                assert_eq!(c, 3);
                // The Skyframe stateCache invalidates everything when starting error bubbling:
                assert_eq!(mail.kind(), MailKind::FreshlyInitialized);
                assert!(env.in_error_bubbling());
                assert_eq!(string_of(result.get_typed(&key2)), Some("val2".into()));
                assert!(
                    result.get_or_throw::<SomeErrorException>(&deps[1]).is_err(),
                    "key3"
                );
                assert_eq!(string_of(result.get_typed(&key4)), None);
                return Err(sky_function_exception_for_test(
                    "Error thrown after partial reevaluation",
                ));
            }

            if *sky_key == key2 {
                assert_eq!(mail.kind(), MailKind::FreshlyInitialized);
                return Ok(Some("val2".into()));
            }

            if *sky_key == key3 {
                assert_eq!(mail.kind(), MailKind::FreshlyInitialized);
                await_latch(
                    &key1_observes_the_value_of_key2,
                    "key1 did not observe key2",
                );
                return Err(sky_function_exception_for_test("key3"));
            }

            assert_eq!(*sky_key, key4);
            assert_eq!(mail.kind(), MailKind::FreshlyInitialized);
            assert_eq!(key4_evaluation_count.fetch_add(1, Ordering::SeqCst) + 1, 1);
            // Java: a latch nobody counts down, awaited until the evaluation's shutdown
            // interrupts it.
            let interrupted = java_sleep(WAIT_TIMEOUT);
            assert!(interrupted.is_err(), "key4 was not interrupted");
            Err(Interrupted.into())
        }
    };
    let ev = partial_reevaluation_evaluator(f);
    let result_values = ev.evaluate(&[SkyKey::new(key1)], &ctx(false, 200)).unwrap();
    let error = result_values
        .get_error(&SkyKey::new(key1))
        .expect("an error for key1");
    assert!(
        error
            .get_exception()
            .is_some_and(|e| e.downcast_ref::<SomeErrorException>().is_some())
    );
    assert_eq!(
        exception_message(error),
        "Error thrown after partial reevaluation"
    );
    assert_eq!(key1_evaluations_inflight.load(Ordering::SeqCst), 0);
    assert_eq!(key1_evaluation_count.load(Ordering::SeqCst), 3);
}
