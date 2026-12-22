//! Tests of the blocking engine that have no Java test: the scenarios of
//! docs/reviews/2026-11-18-skyframe.md, with the results `ParallelEvaluator` gives for them
//! (derived by hand from `Evaluate.run`, `bubbleErrorUp` and `constructResult`; each test says
//! how).

use super::*;
use crate::node_entry::NodeEntry;
use blaze_events::Postable;
use std::panic::{AssertUnwindSafe, catch_unwind};

fn catastrophic(msg: &str) -> ComputeError {
    SkyFunctionException::catastrophic(SomeErrorException(msg.into()), Transience::Persistent)
        .into()
}

fn persistent(msg: impl Into<String>) -> ComputeError {
    SkyFunctionException::persistent(SomeErrorException(msg.into())).into()
}

/// The keys done in the graph (committed), without `ErrorTransienceValue.KEY`.
///
/// Nodes still in flight when an evaluation ends stay in the graph, not done, until the next
/// evaluation deletes them (AbstractInMemoryMemoizingEvaluator.java:134); only done nodes are
/// what an evaluation committed.
fn graph_keys(ev: &Evaluator) -> HashSet<SkyKey> {
    ev.get_all_keys_for_testing()
        .into_iter()
        .filter(|key| *key != *ERROR_TRANSIENCE_KEY && ev.committed_entry(key).is_some())
        .collect()
}

// Review S1-1, scenario A. Java: "cat" commits its catastrophic error and throws the
// SchedulerException; bubbleErrorUp re-runs "top", which rethrows a catastrophic exception:
// bubbleErrorInfo = {top: fromChildErrors(top, {fromException(top's exception)})}, so
// errorMap = {top} and the catastrophe is set (ParallelEvaluator.java:433-447, 575).
#[test]
fn keep_going_catastrophic_rethrow_reports_the_bubbling_root() {
    for p in [1, 4] {
        let tester = new_tester();
        tester
            .set_builder("cat", |_, _| Err(catastrophic("bad")))
            .set_builder("top", |_, env| {
                match env.get_value_or_throw::<T, SomeErrorException>(T("cat"))? {
                    Ok(_) => Ok(None),
                    Err(e) => Err(catastrophic(&format!("top got: {e}"))),
                }
            });
        let ev = tester_evaluator(tester);
        let r = eval(&ev, true, p, &[k("top")]);
        assert_eq!(
            exception_message(singleton_error(&r, &k("top"))),
            "top got: bad"
        );
        assert!(r.get_error(&k("top")).unwrap().is_catastrophic());
        assert_eq!(r.get_catastrophe().unwrap().to_string(), "top got: bad");
        // Java commits nothing above the catastrophic node.
        assert_eq!(graph_keys(&ev), HashSet::from([k("cat")]));
    }
}

// Review S1-1, scenario B. Java: bubbleErrorUp re-runs "mid" (throws a non-catastrophic
// exception: error = fromException(mid's exception)), then "top", which requests [other, mid]:
// "mid" is in bubbleErrorInfo, "other" never started (NULL_MARKER), so "top" returns null and
// gets fromChildErrors(top, {mid's thrown error}). maybeEnsureCatastrophe takes that exception.
// "mid" is requested last: at one thread the worker pops its own queue last-in-first-out
// (NamedForkJoinPool.java:35-39 `asyncMode= false`; JDK 25.0.1 src.zip:
// ForkJoinPool.java:2920-2925), so "mid" runs, and fails, before "other" starts (requested
// first, "other" would run first and spin until an interrupt that never comes, in Java as
// here; review F2 of 2026-12-13).
#[test]
fn keep_going_catastrophe_wrapped_below_a_batch_reports_the_root() {
    for p in [1, 4] {
        let tester = new_tester();
        tester
            .set_builder("cat", |_, _| Err(catastrophic("bad")))
            .set_builder("mid", |_, env| {
                match env.get_value_or_throw::<T, SomeErrorException>(T("cat"))? {
                    Ok(_) => Ok(None),
                    Err(e) => Err(persistent(format!("mid got: {e}"))),
                }
            })
            .set_builder("other", |_, env| {
                // Runs (if at all) until the evaluation fails.
                loop {
                    env.check_interrupted()?;
                    std::thread::sleep(Duration::from_millis(1));
                }
            })
            .set_builder("top", |_, env| {
                let r = env.get_values_and_exceptions(&[k("other"), k("mid")])?;
                let _ = r.get(&k("mid"));
                let _ = r.get(&k("other"));
                assert!(env.values_missing());
                Ok(None)
            });
        let ev = tester_evaluator(tester);
        let r = eval(&ev, true, p, &[k("top")]);
        let error = singleton_error(&r, &k("top"));
        assert_eq!(exception_message(error), "mid got: bad");
        assert!(!error.is_catastrophic());
        assert_eq!(r.get_catastrophe().unwrap().to_string(), "mid got: bad");
        assert_eq!(graph_keys(&ev), HashSet::from([k("cat")]));
    }
}

// Review S1-1: nodes that did not commit leave the graph also when `evaluate` panics.
#[test]
fn crash_leaves_no_uncommitted_node_in_the_graph() {
    let tester = new_tester();
    tester
        .set("leaf", "leaf")
        .set_builder("crash", |_, _| panic!("function crashed"))
        .add_dependency("mid", "leaf")
        .add_dependency("mid", "crash")
        .add_dependency("top", "mid");
    let ev = tester_evaluator(tester);
    let crash = catch_unwind(AssertUnwindSafe(|| ev.evaluate(&[k("top")], &ctx(true, 2))));
    assert!(crash.is_err());
    assert_eq!(graph_keys(&ev), HashSet::from([k("leaf")]));
    // And the evaluator is usable again.
    let r = eval(&ev, true, 2, &[k("leaf")]);
    assert_eq!(*r.get(&T("leaf")).unwrap(), "leaf");
}

#[derive(Debug)]
struct FailedPost(#[allow(dead_code)] &'static str); // read through Debug
impl Postable for FailedPost {
    fn store_for_replay(&self) -> bool {
        true
    }
}

// Review S1-2. Java: neither parent sees the exception in normal evaluation (the dep is null,
// SkyFunctionEnvironment.java:649, 788). bubbleErrorUp re-runs one parent per level
// (`Iterables.getFirst(reverseDeps)`, ParallelEvaluator.java:342) and reports that run's events
// (440-445): one error event and one post, whatever the number of in-flight parents.
#[test]
fn no_keep_going_reports_events_and_posts_of_one_chain_only() {
    for i in 0..60 {
        let p = if i % 3 == 0 { 2 } else { 8 };
        let parents_started = Latch::new(2);
        let tester = new_tester();
        {
            let parents_started = parents_started.clone();
            tester.set_builder("err", move |_, _| {
                // Throw once both parents are in flight: one computes "err" under it, the other
                // waits for it or asks just after it committed.
                parents_started.wait("parents did not start");
                if i % 2 == 0 {
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(persistent("err"))
            });
        }
        for name in ["p1", "p2"] {
            let parents_started = parents_started.clone();
            tester.set_builder(name, move |t, env| {
                parents_started.count_down();
                match env.get_value_or_throw::<T, SomeErrorException>(T("err"))? {
                    Ok(None) => Ok(None),
                    Ok(Some(_)) => panic!("err has no value"),
                    Err(e) => {
                        assert!(env.in_error_bubbling());
                        env.listener()
                            .handle(&Event::error(format!("{t:?}: dep failed")));
                        env.listener().post(Arc::new(FailedPost(t.0)));
                        Err(persistent(format!("{t:?} wraps {e}")))
                    }
                }
            });
        }
        let ev = tester_evaluator(tester);
        let events = Arc::new(StoredEventHandler::new());
        let r = ev
            .evaluate(
                &[k("p1"), k("p2")],
                &EvaluationContext {
                    event_handler: events.clone(),
                    ..ctx(false, p)
                },
            )
            .unwrap();
        assert_eq!(r.error_map().len(), 1, "{r:?}");
        let (root, error) = &r.error_map()[0];
        let root = format!("{root:?}");
        assert_eq!(exception_message(error), format!("{root} wraps err"));
        assert_eq!(messages(&events), vec![format!("{root}: dep failed")]);
        let posts = events.get_posts();
        assert_eq!(posts.len(), 1, "{posts:?}");
        assert_eq!(format!("{:?}", posts[0]), format!("FailedPost({root:?})"));
    }
}

// Review S2-1. Java (ParallelEvaluator.java:343-349): bubbling goes err -> B -> A -> B (A's only
// in-progress reverse dep is B), finds B in bubbleErrorInfo and returns null; constructResult
// then runs the cycle detector: {A: CycleInfo([], [A, B])}, no exception.
#[test]
fn no_keep_going_error_below_a_cycle_through_the_root_reports_the_cycle() {
    for p in [1, 4] {
        for _ in 0..10 {
            let tester = new_tester();
            tester
                .add_dependency("A", "B")
                .set_builder("B", |_, env| {
                    env.get_values_and_exceptions(&[k("err"), k("A")])?;
                    assert!(env.values_missing());
                    Ok(None)
                })
                .set_has_error("err", true);
            let ev = tester_evaluator(tester);
            let r = eval(&ev, false, p, &[k("A")]);
            let error = singleton_error(&r, &k("A"));
            assert!(error.get_exception().is_none(), "{r:?}");
            assert_eq!(
                error.get_cycle_info(),
                &[CycleInfo::create_cycle_info(vec![], vec![k("A"), k("B")])]
            );
        }
    }
}

// Review S2-2. Java: SkyframeLookupResult is the environment; getOrThrow reads
// maybeGetValueFromErrorOrDeps, every dep requested so far by any call
// (SkyFunctionEnvironment.java:463-476, 667-680).
#[test]
fn lookup_result_reads_deps_of_earlier_and_later_requests() {
    for keep_going in [false, true] {
        let tester = new_tester();
        tester
            .set("a", "a")
            .set("b", "b")
            .set("c", "c")
            .set_builder("top", |_, env| {
                let a = env.get_value(T("a"))?;
                let r = env.get_values_and_exceptions(&[k("b")])?;
                let c = env.get_value(T("c"))?;
                if env.values_missing() {
                    return Ok(None);
                }
                assert_eq!(r.get_typed(&T("a")), a);
                assert_eq!(*r.get_typed(&T("b")).unwrap(), "b");
                assert_eq!(r.get_typed(&T("c")), c);
                assert!(!env.values_missing());
                // Never requested: Java sends a bug report, returns null and does not mark
                // values missing.
                assert!(r.get(&k("never requested")).is_none());
                assert!(!env.values_missing());
                Ok(Some("top".into()))
            });
        let ev = tester_evaluator(tester);
        let r = eval(&ev, keep_going, 2, &[k("top")]);
        assert_eq!(*r.get(&T("top")).unwrap(), "top");
    }
}

// Review S2-3: the depth guard cannot start its thread. The claimed key must be finished: the
// evaluation crashes (Java: OutOfMemoryError "unable to create native thread"), it does not
// hang.
#[test]
fn spawn_failure_of_the_depth_guard_crashes_instead_of_hanging() {
    let ev = chain_evaluator();
    // The depth guard's first spawn fails (the root runs on a worker of the evaluation's pool,
    // which is not an engine spawn).
    *ev.spawns_before_failure_for_testing.lock() = Some(0);
    let context = EvaluationContext {
        max_inline_depth: 8,
        ..ctx(true, 2)
    };
    let crash = catch_unwind(AssertUnwindSafe(|| {
        ev.evaluate(&[SkyKey::new(Chain(100, 0))], &context)
    }))
    .expect_err("crash");
    let message = crash.downcast_ref::<String>().expect("message");
    assert!(
        message.contains("unable to create evaluator thread for Chain(100, 8)"),
        "{message}"
    );
    assert_eq!(ev.live_threads(), 0);
    // Nothing stays claimed: the next evaluation computes the same keys.
    *ev.spawns_before_failure_for_testing.lock() = None;
    let r = ev
        .evaluate(&[SkyKey::new(Chain(100, 0))], &context)
        .unwrap();
    assert_eq!(*r.get(&Chain(100, 0)).unwrap(), 100);
}

// Review S2-3: a waiter on the key whose thread could not be started wakes up.
#[test]
fn spawn_failure_wakes_waiters_of_the_claimed_key() {
    for _ in 0..20 {
        let ev = chain_evaluator();
        // Every depth-guard spawn fails (the roots run on workers of the evaluation's pool).
        *ev.spawns_before_failure_for_testing.lock() = Some(0);
        let context = EvaluationContext {
            max_inline_depth: 4,
            ..ctx(true, 2)
        };
        // Both roots run into Chain(40, 20..): one claims a key at depth 4, the other waits.
        let crash = catch_unwind(AssertUnwindSafe(|| {
            ev.evaluate(
                &[SkyKey::new(Chain(40, 0)), SkyKey::new(Chain(40, 2))],
                &context,
            )
        }));
        assert!(crash.is_err());
        assert_eq!(ev.live_threads(), 0);
    }
}

// Review S2-3: batch helpers that cannot start are not needed: the requester drains the batch.
// Since stage 0a the batch's keys are tasks of the evaluation's pool, not engine spawns: this
// checks that an evaluation with every engine spawn refused but no deep key still succeeds.
#[test]
fn spawn_failure_of_batch_helpers_falls_back_to_the_requesting_thread() {
    let ev = fan_evaluator();
    *ev.spawns_before_failure_for_testing.lock() = Some(1);
    let r = ev
        .evaluate(&[SkyKey::new(Fan(4, 0))], &ctx(true, 8))
        .unwrap();
    assert!(!r.has_error());
    assert_eq!(ev.live_threads(), 0);
}

// Review S2-3: no root worker can start: crash.
#[test]
#[ignore = "stage 0a: the roots run on workers of the evaluation's fork-join pool, which are not \
            engine spawns; a worker the OS refuses panics with OutOfMemoryError in the pool \
            (fork_join_pool.rs add_worker), and no hook injects that failure yet"]
#[should_panic(expected = "unable to create evaluator thread")]
fn spawn_failure_of_every_root_worker_crashes() {
    let ev = evaluator();
    *ev.spawns_before_failure_for_testing.lock() = Some(0);
    let _ = ev.evaluate(&[SkyKey::new(Num(30))], &ctx(true, 4));
}

// Review S2-4, first corner. Java: a parent that does not throw gets
// fromChildErrors(parent, {error}) with `error` the leaf failure (ParallelEvaluator.java:298,
// 480-484), not the wrapper built for the node below. With a cycle in the leaf's error (a cached
// keep_going error reused without keep_going) the path to the cycle is [grandparent], not
// [grandparent, parent].
#[test]
fn bubbled_error_of_a_parent_that_does_not_throw_wraps_the_leaf_failure() {
    for p in [1, 4] {
        let tester = new_tester();
        tester
            .add_dependency("cyc", "cyc")
            .add_dependency("parent", "cyc")
            .add_dependency("grandparent", "parent");
        let ev = tester_evaluator(tester);
        let r = eval(&ev, true, p, &[k("cyc")]);
        assert_eq!(
            only_cycle(&r, &k("cyc")),
            CycleInfo::create_cycle_info(vec![], vec![k("cyc")])
        );
        let r = eval(&ev, false, p, &[k("grandparent")]);
        assert_eq!(
            singleton_error(&r, &k("grandparent")).get_cycle_info(),
            &[CycleInfo::create_cycle_info(
                vec![k("grandparent")],
                vec![k("cyc")]
            )]
        );
    }
}

// Review S2-4, second corner. Java (AbstractParallelEvaluator.java:487-546): without keep_going
// a function that throws is committed as the first error even if it requested a dep in error:
// the node is done in the graph, directly transient errors depend on ErrorTransienceValue.KEY,
// and the dep's transitive transience counts.
#[test]
fn no_keep_going_function_that_throws_with_a_dep_in_error_commits_its_own_error() {
    for p in [1, 4] {
        let tester = new_tester();
        tester
            .set_has_transient_error("bad", true)
            .set_builder("top", |_, env| {
                let v = env.get_value(T("bad"))?;
                assert!(v.is_none() && env.values_missing());
                assert!(!env.in_error_bubbling());
                Err(persistent("top's own"))
            });
        let ev = tester_evaluator(tester);
        // The dep's error is cached, so "top" is the first to fail in the second evaluation.
        eval_value_in_error(&ev, &k("bad"));
        let r = eval(&ev, false, p, &[k("top")]);
        let error = singleton_error(&r, &k("top"));
        assert_eq!(exception_message(error), "top's own");
        assert!(!error.is_directly_transient());
        assert!(error.is_transitively_transient());
        let stored = ev
            .get_existing_error_for_testing(&k("top"))
            .expect("committed");
        assert_eq!(exception_message(&stored), "top's own");
        // The undone dep is not recorded (removeUndoneNewlyRequestedDeps does not apply: the dep
        // is done, in error), so "top" depends on "bad".
        assert_eq!(ev.get_direct_deps(&k("top")), vec![k("bad")]);
    }
}

// Review, interleaving 7: a batch whose rest contains the requester's own key.
#[test]
fn batch_with_the_requesters_own_key_is_a_self_cycle() {
    for keep_going in [false, true] {
        for first in [false, true] {
            for _ in 0..10 {
                let tester = new_tester();
                tester.set("Y", "y").set_builder("X", move |_, env| {
                    let keys = if first {
                        [k("X"), k("Y")]
                    } else {
                        [k("Y"), k("X")]
                    };
                    env.get_values_and_exceptions(&keys)?;
                    assert!(env.values_missing());
                    Ok(None)
                });
                let ev = tester_evaluator(tester);
                let r = eval(&ev, keep_going, 8, &[k("X")]);
                assert_eq!(
                    only_cycle(&r, &k("X")),
                    CycleInfo::create_cycle_info(vec![], vec![k("X")])
                );
            }
        }
    }
}

// A state Java cannot reach: a function throws although a dep is missing, and the missing dep
// is below it in a cycle that has already asked for it. Java commits such an error without ever
// evaluating what is below (AbstractParallelEvaluator.java:487); the result is the error, and
// bubbling goes up, not into the cycle below.
#[test]
fn no_keep_going_function_that_throws_above_its_own_cycle_reports_its_error() {
    for deterministic in [false, true] {
        for with_top in [false, true] {
            for p in [1, 4] {
                let tester = new_tester();
                tester
                    .add_dependency("top", "P")
                    .add_dependency("X", "P")
                    .set_builder("P", |_, env| {
                        let v = env.get_value(T("X"))?;
                        assert!(v.is_none() && env.values_missing());
                        Err(persistent("P's own"))
                    });
                let ev = tester_evaluator(tester);
                ev.deterministic_for_testing
                    .store(deterministic, Ordering::SeqCst);
                let root = if with_top { k("top") } else { k("P") };
                let r = eval(&ev, false, p, std::slice::from_ref(&root));
                let error = singleton_error(&r, &root);
                assert_eq!(exception_message(error), "P's own");
                assert!(error.get_cycle_info().is_empty());
            }
        }
    }
}

// Java: SkyFunctionEnvironment.processDepValue sets the thread's interrupt bit when a dep in
// error is requested during error bubbling (624-630); before that the function runs freely.
#[test]
fn check_interrupted_fails_in_error_bubbling_once_a_dep_in_error_was_requested() {
    let tester = new_tester();
    let seen = Arc::new(Mutex::new(vec![]));
    let s = seen.clone();
    tester
        .set("ok", "ok")
        .set_has_error("bad", true)
        .set_builder("top", move |_, env| {
            let bubbling = env.in_error_bubbling();
            let before = env.check_interrupted().is_ok();
            env.get_value(T("ok"))?;
            let after_ok = env.check_interrupted().is_ok();
            env.get_value(T("bad"))?;
            let after_bad = env.check_interrupted().is_ok();
            s.lock().push((bubbling, before, after_ok, after_bad));
            env.check_interrupted()?;
            Ok(None)
        });
    let ev = tester_evaluator(tester);
    let r = eval(&ev, false, 1, &[k("top")]);
    singleton_error(&r, &k("top"));
    assert_eq!(
        *seen.lock(),
        vec![
            // Normal evaluation: "bad" throws, the evaluation is aborting (Java interrupts the
            // threads of a failed evaluation).
            (false, true, true, false),
            // Error bubbling.
            (true, true, true, false),
        ]
    );
}

// Java: SkyFunctionEnvironment.createForError passes parentEntry.getTemporaryDirectDeps().
#[test]
fn get_temporary_direct_deps_in_error_bubbling_are_the_deps_of_the_normal_run() {
    let tester = new_tester();
    let seen = Arc::new(Mutex::new(vec![]));
    let s = seen.clone();
    tester
        .set("ok", "ok")
        .set_has_error("bad", true)
        .set_builder("top", move |_, env| {
            if env.in_error_bubbling() {
                s.lock().push(env.get_temporary_direct_deps().clone());
            }
            env.get_values_and_exceptions(&[k("ok"), k("bad")])?;
            Ok(None)
        });
    let ev = tester_evaluator(tester);
    eval(&ev, false, 1, &[k("top")]);
    let mut expected = GroupedDeps::new();
    expected.append_group(vec![k("ok"), k("bad")]);
    assert_eq!(*seen.lock(), vec![expected]);
}

// Java: SkyFunctionEnvironment.lookupRequestedDep (495-498).
#[test]
#[should_panic(expected = "Error transience key cannot be in requested deps of top")]
fn requesting_the_error_transience_key_is_rejected() {
    let tester = new_tester();
    tester.set_builder("top", |_, env| {
        env.get_value_dyn(&ERROR_TRANSIENCE_KEY)?;
        Ok(None)
    });
    let ev = tester_evaluator(tester);
    let _ = ev.evaluate(&[k("top")], &ctx(true, 1));
}

// The engine API that is not ported fails loudly (AGENTS.md: never guess a value).
#[test]
#[should_panic(expected = "not ported yet: SkyFunctionEnvironment.registerDependencies")]
fn register_dependencies_is_not_ported() {
    let tester = new_tester();
    tester.set_builder("top", |_, env| {
        env.register_dependencies(&[k("a")]);
        Ok(None)
    });
    let ev = tester_evaluator(tester);
    let _ = ev.evaluate(&[k("top")], &ctx(true, 1));
}

// A state Java cannot reach: "Q" asks for "N", whose dep throws the first error, and then "Q"
// throws its own exception (not the first error: ignored). In Java "Q" would have thrown before
// "N" was evaluated and its exception would be the first error. The error still reaches the
// top-level node, through "Q", which throws again in its error-bubbling run.
#[test]
fn no_keep_going_requester_that_throws_after_its_dep_failed_is_still_bubbled_through() {
    for p in [1, 4] {
        let tester = new_tester();
        let q_runs = Arc::new(AtomicUsize::new(0));
        let n = q_runs.clone();
        tester
            .add_dependency("top", "Q")
            .set_builder("Q", move |_, env| {
                n.fetch_add(1, Ordering::SeqCst);
                let v = env.get_value(T("N"))?;
                assert!(v.is_none() && env.values_missing());
                Err(persistent("Q's own"))
            })
            .add_dependency("N", "err")
            .set_has_error("err", true);
        let ev = tester_evaluator(tester);
        let r = eval(&ev, false, p, &[k("top")]);
        assert_eq!(exception_message(singleton_error(&r, &k("top"))), "Q's own");
        assert_eq!(q_runs.load(Ordering::SeqCst), 2);
        assert_eq!(graph_keys(&ev), HashSet::from([k("err")]));
    }
}

// Java: a function that throws although a dep was not done registered nothing with that dep
// (`enqueueChild` runs only after the function returns null), so it is not on the bubbling path
// of that dep's error: it runs once and never sees the exception. (The Java test
// MemoizingEvaluatorTest.raceConditionWithNoKeepGoingErrors_InflightError holds for both orders
// of "request" and "commit"; this pins the order "request first".)
#[test]
fn no_keep_going_waiter_that_throws_is_not_rerun_in_error_bubbling() {
    for _ in 0..20 {
        let other_waiting = Latch::new(1);
        let other_runs = Arc::new(AtomicUsize::new(0));
        let tester = new_tester();
        {
            let other_waiting = other_waiting.clone();
            tester.set_builder("errorKey", move |_, _| {
                other_waiting.wait("otherErrorKey did not start");
                // Let "otherErrorKey" block on this node before it commits.
                std::thread::sleep(Duration::from_millis(10));
                Err(persistent("error"))
            });
        }
        {
            let n = other_runs.clone();
            tester.set_builder("otherErrorKey", move |_, env| {
                n.fetch_add(1, Ordering::SeqCst);
                other_waiting.count_down();
                match env.get_value_or_throw::<T, SomeErrorException>(T("errorKey"))? {
                    Ok(value) => {
                        assert!(value.is_none());
                        Err(persistent("other"))
                    }
                    Err(_) => panic!("the exception reached a function that is not on the path"),
                }
            });
        }
        let ev = tester_evaluator(tester);
        let r = eval(&ev, false, 4, &[k("errorKey"), k("otherErrorKey")]);
        assert_eq!(
            exception_message(singleton_error(&r, &k("errorKey"))),
            "error"
        );
        assert_eq!(other_runs.load(Ordering::SeqCst), 1);
    }
}

// Java: a node whose function returned null for a dep that was not done waits to be restarted
// when the dep is done; after the evaluation has failed the visitor accepts no new work
// (`preventNewEvaluations`), so the node never finishes even if the dep does. The function that
// was blocked in the request here must not commit either.
#[test]
fn requester_of_a_dep_that_finishes_after_the_failure_does_not_commit() {
    for _ in 0..20 {
        let dep_started = Latch::new(1);
        let tester = new_tester();
        {
            let dep_started = dep_started.clone();
            tester.set_builder("dep", move |_, env| {
                dep_started.count_down();
                wait_for_exception(env, "the evaluation did not fail");
                Ok(Some("dep".into()))
            });
        }
        tester.add_dependency("parent", "dep");
        tester.set_builder("fail", move |_, _| {
            dep_started.wait("dep did not start");
            Err(persistent("fail"))
        });
        let ev = tester_evaluator(tester);
        let r = eval(&ev, false, 4, &[k("parent"), k("fail")]);
        assert_eq!(exception_message(singleton_error(&r, &k("fail"))), "fail");
        // "dep" was running when the evaluation failed and committed; "parent" was waiting.
        assert_eq!(graph_keys(&ev), HashSet::from([k("dep"), k("fail")]));
        // The next evaluation builds "parent" on the committed "dep".
        let computed = ev.computed_count();
        let r = eval(&ev, false, 4, &[k("parent")]);
        assert_eq!(*r.get(&T("parent")).unwrap(), "dep");
        assert_eq!(ev.computed_count(), computed + 1);
    }
}

// Review round 2, NEW-1. Root "K" requests "Y"; "Y" requests "X" and throws its own exception
// when "X" is missing; "X" requests "K". Java (AbstractParallelEvaluator.java:487-546): "Y"
// throws in the run that requested "X", so its error is committed and "X" is never evaluated;
// bubbleErrorUp goes Y -> K, "K" has no reverse dep and is top-level:
// {K: fromChildErrors(K, {Y's error})}. Here the request evaluated "X", which registered with
// "K"; the walk must not go down into it.
#[test]
fn no_keep_going_walk_does_not_go_below_the_thrower_through_a_cycle() {
    for deterministic in [false, true] {
        for p in [1, 4] {
            let tester = new_tester();
            let k_runs = Arc::new(AtomicUsize::new(0));
            let x_runs = Arc::new(AtomicUsize::new(0));
            let (kn, xn) = (k_runs.clone(), x_runs.clone());
            tester
                .set_builder("K", move |_, env| {
                    kn.fetch_add(1, Ordering::SeqCst);
                    Ok(env.get_value(T("Y"))?.map(|v| (*v).clone()))
                })
                .set_builder("Y", |_, env| {
                    let v = env.get_value(T("X"))?;
                    assert!(v.is_none() && env.values_missing());
                    Err(persistent("Y's own"))
                })
                .set_builder("X", move |_, env| {
                    xn.fetch_add(1, Ordering::SeqCst);
                    Ok(env.get_value(T("K"))?.map(|v| (*v).clone()))
                });
            let ev = tester_evaluator(tester);
            ev.deterministic_for_testing
                .store(deterministic, Ordering::SeqCst);
            let r = eval(&ev, false, p, &[k("K")]);
            let error = singleton_error(&r, &k("K"));
            assert_eq!(exception_message(error), "Y's own");
            assert!(error.get_cycle_info().is_empty());
            // "K": the normal run and the error-bubbling run. "X" is not on the path.
            assert_eq!(k_runs.load(Ordering::SeqCst), 2);
            assert_eq!(x_runs.load(Ordering::SeqCst), 1);
            assert_eq!(graph_keys(&ev), HashSet::from([k("Y")]));
        }
    }
}

// NEW-1 with a second top-level key on the cycle. Java evaluates "X" as a top-level key: it
// requests "K" and registers with it, so bubbling goes Y -> K -> X, and "X", which has no
// reverse dep ("Y" threw, it never registered), is top-level: both report Y's error.
#[test]
fn no_keep_going_walk_reaches_a_top_level_key_below_the_thrower() {
    for _ in 0..20 {
        let tester = new_tester();
        tester
            .add_dependency("K", "Y")
            .set_builder("Y", |_, env| {
                let v = env.get_value(T("X"))?;
                assert!(v.is_none() && env.values_missing());
                Err(persistent("Y's own"))
            })
            .add_dependency("X", "K");
        let ev = tester_evaluator(tester);
        // One worker: "K" is evaluated first, "X" under "Y".
        let r = eval(&ev, false, 1, &[k("K"), k("X")]);
        assert_eq!(r.error_map().len(), 2, "{r:?}");
        for key in ["K", "X"] {
            let error = r.get_error(&k(key)).unwrap();
            assert_eq!(exception_message(error), "Y's own");
            assert!(error.get_cycle_info().is_empty());
        }
    }
}

// NEW-1: what the thrower's missing dep went on to request is below the thrower as well.
#[test]
fn no_keep_going_walk_skips_everything_only_the_throwers_missing_dep_requested() {
    for p in [1, 4] {
        let tester = new_tester();
        tester
            .add_dependency("top", "K")
            .add_dependency("K", "Y")
            .set_builder("Y", |_, env| {
                let v = env.get_value(T("X"))?;
                assert!(v.is_none() && env.values_missing());
                Err(persistent("Y's own"))
            })
            // X -> Z -> {K, top}: both registrations are from below "Y".
            .add_dependency("X", "Z")
            .add_dependency("Z", "K")
            .add_dependency("Z", "top");
        let ev = tester_evaluator(tester);
        ev.deterministic_for_testing.store(true, Ordering::SeqCst);
        let r = eval(&ev, false, p, &[k("top")]);
        let error = singleton_error(&r, &k("top"));
        assert_eq!(exception_message(error), "Y's own");
        assert!(error.get_cycle_info().is_empty());
    }
}

// Java: an InMemoryMemoizingEvaluator with keepEdges = false (EdgelessInMemoryGraphImpl, every
// evaluation at Version.constant()): values are memoized; an injection over a done node removes
// it first (AbstractInMemoryMemoizingEvaluator.pruneInjectedValues, "No incrementality"); a node
// that depended on it keeps its value, as nothing records the edge.
#[test]
fn keep_edges_false_memoizes_and_injects_without_edges() {
    let tester = new_tester();
    tester.add_dependency_key(k("top"), nk("leaf"));
    let ev = EvaluatorBuilder::new()
        .client(tester.clone())
        .function(T::FUNCTION, TestFunction)
        .function(N::FUNCTION, TestFunction)
        .keep_edges(false)
        .inject(N("leaf"), "leaf".to_string())
        .build();
    let r = eval(&ev, false, 2, &[k("top")]);
    assert_eq!(*r.get(&T("top")).unwrap(), "leaf");
    let computed = ev.computed_count();
    let r = eval(&ev, false, 2, &[k("top")]);
    assert_eq!(*r.get(&T("top")).unwrap(), "leaf");
    assert_eq!(ev.computed_count(), computed);

    ev.inject(N("leaf"), "other".to_string());
    let r = eval(&ev, false, 2, &[nk("leaf"), k("top")]);
    assert_eq!(*r.get(&N("leaf")).unwrap(), "other");
    assert_eq!(*r.get(&T("top")).unwrap(), "leaf");
    // Java: DelegatingWalkableGraph.getDirectDeps on a node that keeps no edges.
    let deps = catch_unwind(AssertUnwindSafe(|| ev.get_direct_deps(&k("top"))));
    assert!(deps.is_err());
}

// PORT: Blaze only. A probe of the engine's documented deviation at the "Threw" path of
// `Run::resolve` (engine.md (b), `AbstractParallelEvaluator.java:494-520`): a function that throws
// although it is not the first error keeps the reverse-dep registrations of the deps it saw not
// done, where Java's node would have registered nothing. The node stays in flight; the next
// evaluation deletes it (`AbstractInMemoryMemoizingEvaluator.evaluate` deletes the in-flight
// keys) and must take it out of the reverse deps of those deps, here a dep that finished (done)
// after the thrower saw it not done. Expected values: Java's graph has no edge from "d" to "p"
// (p registered nothing), so the invalidation of "d" dirties nothing but "d", and "p" rebuilds.
#[test]
fn thrower_after_first_error_leaves_no_reverse_dep_after_in_flight_deletion() {
    for _ in 0..10 {
        let tester = MemoizingTester::new();
        let error = k("error");
        let d = nk("d");
        let p = k("p");
        let d_started = Latch::new(1);
        tester.set_chained_key(
            error.clone(),
            Chained {
                wait_to_finish: Some(d_started.clone()),
                ..Chained::default()
            },
        );
        tester.set_builder_key(d.clone(), move |_, env| {
            d_started.count_down();
            // d finishes after the evaluation has failed: p, blocked in its request, sees it
            // not done.
            wait_for_exception(env, "error not thrown");
            Ok(Some("d".into()))
        });
        {
            let d = d.clone();
            tester.set_builder_key(p.clone(), move |_, env| {
                let v = env.get_value_dyn(&d)?;
                if v.is_some() {
                    return Ok(dep_string(v));
                }
                // Not the first error: dropped.
                Err(SkyFunctionException::persistent(SomeErrorException("p".into())).into())
            });
        }
        let r = tester.eval(false, &[error.clone(), p.clone()]);
        assert!(r.has_error(), "{r:?}");
        // The next evaluation deletes the in-flight nodes and dirties "d".
        tester.with_key(d.clone(), |s| s.builder = None);
        tester.set_key(d.clone(), "d2");
        tester.invalidate();
        let r = tester.eval(false, std::slice::from_ref(&d));
        assert_eq!(*r.get(&N("d")).unwrap(), "d2");
        assert!(tester.evaluator.node(&p).is_none());
        let rdeps = tester.evaluator.get_reverse_deps(std::slice::from_ref(&d));
        assert!(
            rdeps.iter().all(|(_, r)| !r.contains(&p)),
            "stale reverse dep: {rdeps:?}"
        );
        let r = tester.eval(false, std::slice::from_ref(&p));
        assert_eq!(*r.get(&T("p")).unwrap(), "d2");
    }
}

// PORT: Blaze only. A probe of in-flight deletion when the in-flight node was dirty
// (`InvalidatingNodeVisitor.java:229-400`, `DeletingNodeVisitor`): "mid" is dirty and is
// interrupted while it rebuilds; its parent "top" is dirty and is not requested. The next
// evaluation deletes "mid" (in flight) and, with it, its reverse transitive closure ("top"); a
// later evaluation of "top" builds both from scratch. Expected values: Java deletes the reverse
// transitive closure of an in-flight key (`DeletingNodeVisitor.visit`), and the functions' values.
#[test]
fn in_flight_dirty_node_is_deleted_with_its_dirty_parents() {
    let tester = MemoizingTester::new();
    let top = k("top");
    let mid = nk("mid");
    let leaf = nk("leaf");
    tester.add_dependency_key(top.clone(), mid.clone());
    tester.add_dependency_key(mid.clone(), leaf.clone());
    tester.set_key(leaf.clone(), "leaf");
    assert_eq!(tester.eval_and_get(false, &top), "leaf");
    // mid is changed and interrupted while it rebuilds; top is dirty and not requested.
    tester.get_or_create(mid.clone(), /* mark_as_modified= */ true);
    let interrupt = tester.evaluator.interrupt_flag();
    tester.set_builder_key(mid.clone(), move |_, env| {
        interrupt.store(true, Ordering::SeqCst);
        env.check_interrupted()?;
        panic!("not interrupted");
    });
    tester.invalidate();
    assert_eq!(
        tester.try_eval(false, std::slice::from_ref(&mid)).err(),
        Some(Interrupted)
    );
    tester.evaluator.clear_interrupt();
    assert!(
        tester
            .evaluator
            .node(&top)
            .is_some_and(|n| n.lock().entry.is_dirty())
    );
    // The next evaluation deletes mid, in flight, and its reverse transitive closure.
    tester.with_key(mid.clone(), |s| s.builder = None);
    let r = tester.eval(false, std::slice::from_ref(&leaf));
    assert_eq!(*r.get(&N("leaf")).unwrap(), "leaf");
    assert!(tester.evaluator.node(&mid).is_none());
    assert!(tester.evaluator.node(&top).is_none());
    assert!(
        tester
            .evaluator
            .get_reverse_deps(std::slice::from_ref(&leaf))
            .iter()
            .all(|(_, r)| r.is_empty())
    );
    tester.set_key(leaf, "leaf2");
    tester.invalidate();
    assert_eq!(tester.eval_and_get(false, &top), "leaf2");
}

// Review S1-1 of docs/reviews/2026-12-12-performance-engine.md: the last batch helper counts
// itself done, then locks and notifies the completion state. The requester may see the count at
// zero, leave `eval_batch` and reuse its stack before the helper gets to the lock, so that state
// must not live in the requester's frame. The test hook holds the helper between the count and
// the lock while the requester returns and overwrites its stack; with the state on that stack the
// helper locks garbage (parking_lot parks forever on a byte with the lock bit set) and the
// evaluator's pool never joins.
#[test]
fn batch_helper_notifies_after_the_requester_left_the_batch() {
    // Overwrites the stack below the caller and keeps it so until the helper has woken up.
    #[inline(never)]
    fn scribble_stack() {
        let mut buf = [0xFFu8; 256 << 10];
        std::hint::black_box(&mut buf);
        std::thread::sleep(Duration::from_millis(1500));
        std::hint::black_box(&mut buf);
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let tester = new_tester();
        tester
            .set_builder("slow", |_, _| {
                std::thread::sleep(Duration::from_millis(300));
                Ok(Some("slow".into()))
            })
            .set("fast", "fast")
            .set_builder("top", |_, env| {
                // "slow" is the first pending key: the requester computes it; "fast" goes to the
                // helper, which finishes first and then sleeps in the hook.
                let r = env.get_values_and_exceptions(&[k("slow"), k("fast")])?;
                scribble_stack();
                if env.values_missing() {
                    return Ok(None);
                }
                assert_eq!(*r.get_typed(&T("slow")).unwrap(), "slow");
                assert_eq!(*r.get_typed(&T("fast")).unwrap(), "fast");
                Ok(Some("top".into()))
            });
        let ev = tester_evaluator(tester);
        *ev.batch_completion_delay_for_testing.lock() = Some(Duration::from_millis(1000));
        let r = eval(&ev, true, 2, &[k("top")]);
        assert_eq!(*r.get(&T("top")).unwrap(), "top");
        // The pool belongs to the evaluation (`Run`) and was joined when `eval` returned, so the
        // helper's notification has finished by now (review N-4 of 2026-12-12).
        drop(ev);
        tx.send(()).unwrap();
    });
    rx.recv_timeout(Duration::from_secs(20))
        .expect("the batch helper never finished its notification");
}

/// The value of `name`'s node read without a dependency (Java
/// `getExistingEntryAtCurrentlyEvaluatingVersion(key).toValue()`), as a string.
fn existing_value(env: &Environment<'_>, key: &SkyKey) -> Option<String> {
    env.get_existing_entry_at_currently_evaluating_version(key)
        .and_then(|entry| entry.to_value())
        .map(|v| v.downcast_ref::<String>().expect("a string").clone())
}

/// A function reads a done node that is not one of its deps, its own node while it is evaluated,
/// and a key the graph does not have, through
/// `MemoizingEvaluator.getExistingEntryAtCurrentlyEvaluatingVersion` and `NodeEntry.toValue`
/// (ActionExecutionFunction.lookupInput reads the inputs beneath a requested nested set so,
/// ActionExecutionFunction.java:1128-1142). Java: the read adds no edge
/// (AbstractInMemoryMemoizingEvaluator.java:288 only looks the node up); `toValue` gives a done
/// node's value, the last built value of a node that is not done, and null for a node never built
/// (AbstractInMemoryNodeEntry.java:137-156); a key without a node gives a null entry.
#[test]
fn existing_entry_read_adds_no_dependency() {
    let tester = MemoizingTester::new();
    // A non-hermetic leaf, so that it can be changed.
    tester
        .set_key(nk("leaf"), "x")
        .add_dependency_key(k("set"), nk("leaf"));
    tester.set_builder("top", |_, env| {
        let Some(set) = env.get_value(T("set"))? else {
            return Ok(None);
        };
        let leaf = existing_value(env, &nk("leaf"));
        let own = existing_value(env, &k("top"));
        let absent = env
            .get_existing_entry_at_currently_evaluating_version(&k("absent"))
            .is_none();
        Ok(Some(format!("{set}|{leaf:?}|{own:?}|{absent}")))
    });
    let r = tester.eval(false, &[k("top")]);
    let first = r#"x|Some("x")|None|true"#;
    assert_eq!(*r.get(&T("top")).unwrap(), first);
    assert_eq!(tester.evaluator.get_direct_deps(&k("top")), vec![k("set")]);
    assert!(
        tester.evaluator.get_reverse_deps(&[nk("leaf")])[0]
            .1
            .iter()
            .all(|rdep| *rdep != k("top"))
    );
    assert!(
        tester
            .evaluator
            .graph
            .get_if_present(&k("absent"))
            .is_none()
    );

    // A node that is not done reads as its last build: `top` itself while it is rebuilt.
    tester.set_key(nk("leaf"), "y");
    tester.invalidate();
    let r = tester.eval(false, &[k("top")]);
    assert_eq!(
        *r.get(&T("top")).unwrap(),
        format!(r#"y|Some("y")|Some({first:?})|true"#)
    );
    assert_eq!(tester.evaluator.get_direct_deps(&k("top")), vec![k("set")]);
}

/// A child that panics while its sibling in the same batch waits: the evaluation ends with the
/// crash (root's S1 of 2026-12-13, the hang in `BatchGuard::join` under
/// `get_values_and_exceptions`; `get_module_files`' shape).
///
/// Java: the unchecked exception leaves `Evaluate.run` (AbstractParallelEvaluator.java:548) to the
/// visitor's critical-error path, which interrupts the tasks in flight
/// (AbstractQueueVisitor.java:643 `interruptInFlightTasks`) and waits for them to end
/// (AbstractQueueVisitor.java:593 `reallyAwaitTermination`); the evaluation then rethrows the
/// crash. A sibling that waits interruptibly ends at the interrupt, so `evaluate` returns.
#[test]
fn batch_child_panic_interrupts_its_waiting_sibling() {
    use blaze_util::concurrent::count_down_latch::CountDownLatch;
    let b_started = Latch::new(1);
    let never = Arc::new(CountDownLatch::new(1));
    let b_interrupted = Arc::new(AtomicBool::new(false));
    let tester = new_tester();
    {
        let b_started = b_started.clone();
        tester.set_builder("a", move |_, _| {
            b_started.wait("b did not start");
            panic!("IllegalArgumentException: a crashed");
        });
    }
    {
        let b_started = b_started.clone();
        let never = never.clone();
        let b_interrupted = b_interrupted.clone();
        tester.set_builder("b", move |_, _| {
            b_started.count_down();
            match never.await_() {
                Ok(()) => panic!("nobody opens the latch"),
                Err(_) => {
                    b_interrupted.store(true, Ordering::SeqCst);
                    Err(Interrupted.into())
                }
            }
        });
    }
    tester.add_dependency("p", "a").add_dependency("p", "b");
    tester.with("p", |s| s.batch = true);
    let ev = Arc::new(tester_evaluator(tester));
    let (sender, receiver) = std::sync::mpsc::channel();
    {
        let ev = ev.clone();
        std::thread::spawn(move || {
            let r = catch_unwind(AssertUnwindSafe(|| ev.evaluate(&[k("p")], &ctx(false, 4))));
            let _ = sender.send(r.err().map(|p| crash_text(&*p)));
        });
    }
    let crash = receiver
        .recv_timeout(WAIT_TIMEOUT)
        .expect("evaluate did not end: the crash left the evaluation waiting");
    let crash = crash.expect("evaluate returned instead of rethrowing the crash");
    assert!(crash.contains("a crashed"), "{crash}");
    assert!(b_interrupted.load(Ordering::SeqCst));
}

/// The same, with a sibling that does not see interrupts: Java waits for it
/// (AbstractQueueVisitor.java:593 `reallyAwaitTermination` waits for every task in flight after
/// interrupting them), so `evaluate` ends only once the sibling ends, and then with the crash.
#[test]
fn batch_child_panic_waits_for_an_uninterruptible_sibling() {
    use blaze_util::concurrent::count_down_latch::CountDownLatch;
    let b_started = Latch::new(1);
    let a_crashing = Latch::new(1);
    let release_b = Arc::new(CountDownLatch::new(1));
    let tester = new_tester();
    {
        let b_started = b_started.clone();
        let a_crashing = a_crashing.clone();
        tester.set_builder("a", move |_, _| {
            b_started.wait("b did not start");
            a_crashing.count_down();
            panic!("IllegalArgumentException: a crashed");
        });
    }
    {
        let b_started = b_started.clone();
        let release_b = release_b.clone();
        tester.set_builder("b", move |_, _| {
            b_started.count_down();
            assert!(
                release_b.await_uninterruptibly(WAIT_TIMEOUT),
                "b was not released"
            );
            Ok(Some("b".to_string()))
        });
    }
    tester.add_dependency("p", "a").add_dependency("p", "b");
    tester.with("p", |s| s.batch = true);
    let ev = Arc::new(tester_evaluator(tester));
    let (sender, receiver) = std::sync::mpsc::channel();
    {
        let ev = ev.clone();
        std::thread::spawn(move || {
            let r = catch_unwind(AssertUnwindSafe(|| ev.evaluate(&[k("p")], &ctx(false, 4))));
            let _ = sender.send(r.err().map(|p| crash_text(&*p)));
        });
    }
    a_crashing.wait("a did not crash");
    // The crash is recorded and the sibling still runs: the evaluation waits for it.
    assert!(
        receiver.recv_timeout(Duration::from_millis(300)).is_err(),
        "evaluate ended while a task was still in flight"
    );
    release_b.count_down();
    let crash = receiver
        .recv_timeout(WAIT_TIMEOUT)
        .expect("evaluate did not end after the sibling ended");
    let crash = crash.expect("evaluate returned instead of rethrowing the crash");
    assert!(crash.contains("a crashed"), "{crash}");
}

/// The text of a crash rethrown by `evaluate`.
fn crash_text(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| {
            payload
                .downcast_ref::<&'static str>()
                .map(|s| s.to_string())
        })
        .unwrap_or_else(|| "<payload not text>".to_string())
}
