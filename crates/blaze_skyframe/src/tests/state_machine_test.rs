//! Port of `src/test/java/com/google/devtools/build/skyframe/StateMachineTest.java`.
//!
//! PORT: Java drives the machine in a `SkyFunction` whose `SkyKeyComputeState` keeps the driver
//! across Skyframe restarts, and counts the restarts. Blaze's evaluator blocks (no restarts, no
//! compute state): the function drives its machine to the end in one run. In a fresh graph Java
//! restarts once per round of lookups (each round requests keys that are not done yet), so the
//! tests count the driver's rounds (its grouped requests) where Java counts restarts. Tests that
//! observe the restart mechanics themselves (a key primed by a first run, the state dropped in
//! error bubbling, a graph where some values are already done) are ignored with their reason.
//! Java's `rootKeySkipsBatchPrefetch` parameter selects a key that skips the batch prefetch of a
//! restart; without restarts both keys behave alike, and the tests use the plain key.

use super::*;
use crate::state::{
    BatchCallback, Driver, LookupEnvironment, Next, ProduceError, StateMachine, Tasks,
    ValueOrExceptionProducer, done, next, run_for_testing, state,
};
use crate::{QueryDepCallback, SkyError};
use std::sync::atomic::{AtomicUsize, Ordering};

const DONE_VALUE: &str = "DONE";
const SUCCESS_VALUE: &str = "SUCCESS";

/// `predefineCommonEntries`: A1..A3 and B1..B3 have their names as constant values.
fn tester_with_common_entries() -> Arc<Tester> {
    let tester = new_tester();
    for name in ["A1", "A2", "A3", "B1", "B2", "B3"] {
        tester.set(name, name);
    }
    tester
}

/// `assertThatEvaluationResult(result).hasSingletonErrorThat(key)`: an error, an error map of one
/// entry and no values. (Java's `hasErrorEntryForKeyThat(key)` wraps `getError(key)` in a subject
/// without asserting on it, so the key itself is not checked.)
// Java: src/test/java/com/google/devtools/build/skyframe/EvaluationResultSubject.java:73 EvaluationResultSubject.hasSingletonErrorThat
fn has_singleton_error_that(result: &EvaluationResult) {
    assert!(result.has_error(), "{result:?}");
    assert_eq!(result.error_map().len(), 1, "{result:?}");
    assert!(result.key_names().is_empty(), "{result:?}");
}

/// A value as its string.
fn string_of(v: &SkyValue) -> String {
    v.downcast_ref::<String>().expect("a String value").clone()
}

/// `SkyValueSink`: verifies that the value is set no more than once.
#[derive(Clone, Default)]
struct SkyValueSink(Arc<Mutex<Option<String>>>);

impl SkyValueSink {
    fn accept(&self, value: SkyValue) {
        let mut v = self.0.lock();
        assert!(v.is_none(), "set twice");
        *v = Some(string_of(&value));
    }
    fn get(&self) -> Option<String> {
        self.0.lock().clone()
    }
    fn consumer(&self) -> impl FnOnce(SkyValue) + 'static {
        let sink = self.clone();
        move |v| sink.accept(v)
    }
}

/// Counts the rounds of grouped requests a driver makes (Java: the restarts of a fresh graph).
struct CountingEnv<'e, 'a> {
    env: &'e mut Environment<'a>,
    rounds: &'e AtomicUsize,
}

impl LookupEnvironment for CountingEnv<'_, '_> {
    fn look_up_one(
        &mut self,
        key: &SkyKey,
        callback: &mut dyn QueryDepCallback,
    ) -> Result<bool, Interrupted> {
        self.rounds.fetch_add(1, Ordering::SeqCst);
        self.env.look_up_one(key, callback)
    }
    fn look_up_batch(
        &mut self,
        keys: &[SkyKey],
        callbacks: &mut dyn BatchCallback,
    ) -> Result<Vec<bool>, Interrupted> {
        self.rounds.fetch_add(1, Ordering::SeqCst);
        self.env.look_up_batch(keys, callbacks)
    }
    fn look_up_previously_requested(
        &mut self,
        keys: &[SkyKey],
        callbacks: &mut dyn BatchCallback,
    ) -> Result<Vec<bool>, Interrupted> {
        self.env.look_up_previously_requested(keys, callbacks)
    }
}

type Factory = Arc<dyn Fn() -> Box<dyn StateMachine<'static>> + Send + Sync>;

/// `defineRootMachine`: the function of "root" drives the machine and has value DONE. Returns
/// the rounds of its first run (Java: the restart count).
fn define_root_machine(tester: &Tester, factory: Factory) -> Arc<AtomicUsize> {
    let rounds = Arc::new(AtomicUsize::new(0));
    let first_run_rounds = rounds.clone();
    let runs = Arc::new(AtomicUsize::new(0));
    tester.set_builder("root", move |_, env| {
        let run = runs.fetch_add(1, Ordering::SeqCst);
        let counter = AtomicUsize::new(0);
        let mut driver = Driver::new(factory());
        let done = driver
            .drive(&mut CountingEnv {
                env,
                rounds: &counter,
            })
            .map_err(ComputeError::Interrupted)?;
        if run == 0 {
            first_run_rounds.store(counter.load(Ordering::SeqCst), Ordering::SeqCst);
        }
        Ok(done.then(|| DONE_VALUE.to_owned()))
    });
    rounds
}

/// `evalMachine`: evaluates the root machine (no keep_going) and returns its rounds.
fn eval_machine(tester: Arc<Tester>, factory: Factory) -> usize {
    let rounds = define_root_machine(&tester, factory);
    let ev = tester_evaluator(tester);
    let result = eval(&ev, false, 4, &[k("root")]);
    assert_eq!(
        result.get(&T("root")).as_deref().map(String::as_str),
        Some(DONE_VALUE)
    );
    rounds.load(Ordering::SeqCst)
}

/// `runMachine`: runs the machine with the testing evaluator (keep_going); true if no error.
fn run_machine(tester: Arc<Tester>, root: Box<dyn StateMachine<'static>>) -> bool {
    let ev = tester_evaluator(tester);
    let result = run_for_testing(root, &ev, &ctx(true, 4)).expect("not interrupted");
    !result.expect("an evaluation").has_error()
}

/// `TwoStepMachine`: two states, one lookup each.
fn two_step_machine(sink1: SkyValueSink, sink2: SkyValueSink) -> Box<dyn StateMachine<'static>> {
    state(move |tasks| {
        tasks.look_up(k("A1"), sink1.consumer());
        next(move |tasks| {
            tasks.look_up(k("A2"), sink2.consumer());
            done()
        })
    })
}

// Java: src/test/java/com/google/devtools/build/skyframe/StateMachineTest.java:206 StateMachineTest.smoke
#[test]
fn smoke() {
    for use_testing_evaluator in [false, true] {
        let tester = tester_with_common_entries();
        let v1 = SkyValueSink::default();
        let v2 = SkyValueSink::default();
        let (a, b) = (v1.clone(), v2.clone());
        let factory: Factory = Arc::new(move || two_step_machine(a.clone(), b.clone()));
        if use_testing_evaluator {
            assert!(run_machine(tester, factory()));
        } else {
            assert_eq!(eval_machine(tester, factory), 2);
        }
        assert_eq!(v1.get().as_deref(), Some("A1"));
        assert_eq!(v2.get().as_deref(), Some("A2"));
    }
}

/// `ExampleWithSubmachines`: two submachines of three lookups each, run in parallel.
fn example_with_submachines(sinks: [SkyValueSink; 6]) -> Box<dyn StateMachine<'static>> {
    let [a1, a2, a3, b1, b2, b3] = sinks;
    fn chain(keys: [&'static str; 3], sinks: [SkyValueSink; 3]) -> Box<dyn StateMachine<'static>> {
        let [s1, s2, s3] = sinks;
        state(move |tasks| {
            tasks.look_up(k(keys[0]), s1.consumer());
            next(move |tasks| {
                tasks.look_up(k(keys[1]), s2.consumer());
                next(move |tasks| {
                    tasks.look_up(k(keys[2]), s3.consumer());
                    done()
                })
            })
        })
    }
    state(move |tasks| {
        // Starts submachines in parallel.
        tasks.enqueue(chain(["A1", "A2", "A3"], [a1, a2, a3]));
        tasks.enqueue(chain(["B1", "B2", "B3"], [b1, b2, b3]));
        done()
    })
}

// Java: src/test/java/com/google/devtools/build/skyframe/StateMachineTest.java:283 StateMachineTest.parallelSubmachines_runInParallel
#[test]
fn parallel_submachines_run_in_parallel() {
    for use_testing_evaluator in [false, true] {
        let tester = tester_with_common_entries();
        let sinks: [SkyValueSink; 6] = Default::default();
        let for_factory = sinks.clone();
        let factory: Factory = Arc::new(move || example_with_submachines(for_factory.clone()));
        if use_testing_evaluator {
            assert!(run_machine(tester, factory()));
        } else {
            assert_eq!(eval_machine(tester, factory), 3);
        }
        let got: Vec<Option<String>> = sinks.iter().map(SkyValueSink::get).collect();
        let want: Vec<Option<String>> = ["A1", "A2", "A3", "B1", "B2", "B3"]
            .iter()
            .map(|s| Some((*s).to_owned()))
            .collect();
        assert_eq!(got, want);
    }
}

/// The rounds of [`example_with_submachines`] interleave the two chains: each round requests the
/// next key of both, in the order the chains were enqueued (Java: the driver's global FIFO).
#[test]
fn parallel_submachines_interleave_their_lookups_round_by_round() {
    let tester = tester_with_common_entries();
    let requests = Arc::new(Mutex::new(Vec::<Vec<SkyKey>>::new()));
    let order = requests.clone();
    tester.set_builder("root", move |_, env| {
        struct Recording<'e, 'a> {
            env: &'e mut Environment<'a>,
            requests: &'e Mutex<Vec<Vec<SkyKey>>>,
        }
        impl LookupEnvironment for Recording<'_, '_> {
            fn look_up_one(
                &mut self,
                key: &SkyKey,
                callback: &mut dyn QueryDepCallback,
            ) -> Result<bool, Interrupted> {
                self.requests.lock().push(vec![key.clone()]);
                self.env.look_up_one(key, callback)
            }
            fn look_up_batch(
                &mut self,
                keys: &[SkyKey],
                callbacks: &mut dyn BatchCallback,
            ) -> Result<Vec<bool>, Interrupted> {
                self.requests.lock().push(keys.to_vec());
                self.env.look_up_batch(keys, callbacks)
            }
            fn look_up_previously_requested(
                &mut self,
                keys: &[SkyKey],
                callbacks: &mut dyn BatchCallback,
            ) -> Result<Vec<bool>, Interrupted> {
                self.env.look_up_previously_requested(keys, callbacks)
            }
        }
        let mut driver = Driver::new(example_with_submachines(Default::default()));
        let done = driver
            .drive(&mut Recording {
                env,
                requests: &order,
            })
            .map_err(ComputeError::Interrupted)?;
        Ok(done.then(|| DONE_VALUE.to_owned()))
    });
    let ev = tester_evaluator(tester);
    assert!(!eval(&ev, false, 4, &[k("root")]).has_error());
    assert_eq!(
        *requests.lock(),
        vec![
            vec![k("A1"), k("B1")],
            vec![k("A2"), k("B2")],
            vec![k("A3"), k("B3")]
        ]
    );
}

// Java: src/test/java/com/google/devtools/build/skyframe/StateMachineTest.java:309 StateMachineTest.parallelSubmachines_shorteningBothPathsReducesRestarts
#[test]
#[ignore = "counts the restarts saved by values already done (A1, B3); Blaze's evaluator does not restart, and the rounds stay those of a fresh graph (3)"]
fn parallel_submachines_shortening_both_paths_reduces_restarts() {}

// Java: src/test/java/com/google/devtools/build/skyframe/StateMachineTest.java:335 StateMachineTest.unhandledException
#[test]
#[ignore = "observes the restart that reveals A1's error before B2 is requested and the state machine re-instantiated in error bubbling; Blaze's driver sees A1's error in the round of B1 and goes on to B2 as Java does when the values are done"]
fn unhandled_exception() {}

// Java: src/test/java/com/google/devtools/build/skyframe/StateMachineTest.java:377 StateMachineTest.handledException
#[test]
fn handled_exception() {
    for keep_going in [false, true] {
        let tester = tester_with_common_entries();
        tester
            .unset_constant_value(k("A1"))
            .set_has_error("A1", true);
        let a1 = SkyValueSink::default();
        let error = Arc::new(Mutex::new(None::<SomeErrorException>));
        let (a1_for, error_for) = (a1.clone(), error.clone());
        let factory: Factory = Arc::new(move || {
            let (a1, error) = (a1_for.clone(), error_for.clone());
            state(move |tasks| {
                // Fully swallows the error.
                tasks.look_up_or_throw(
                    k("A1"),
                    |e: &SkyError| e.downcast_ref::<SomeErrorException>().cloned(),
                    move |r| match r {
                        Ok(v) => a1.accept(v),
                        Err(e) => *error.lock() = Some(e),
                    },
                );
                done()
            })
        });
        let rounds = define_root_machine(&tester, factory);
        let ev = tester_evaluator(tester);
        let result = eval(&ev, keep_going, 4, &[k("root")]);
        if keep_going {
            // In keepGoing mode, the swallowed error vanishes.
            assert_eq!(
                result.get(&T("root")).as_deref().map(String::as_str),
                Some(DONE_VALUE)
            );
            assert!(!result.has_error());
        } else {
            // In nokeepGoing mode, the error is processed in error bubbling, but the function does
            // not complete and the error is still propagated to the top level.
            assert!(result.get(&T("root")).is_none());
            has_singleton_error_that(&result);
        }
        assert_eq!(rounds.load(Ordering::SeqCst), 1);
        assert!(a1.get().is_none());
        assert!(error.lock().is_some(), "keep_going={keep_going}");
    }
}

/// `StringOrExceptionProducer`: a lookup of A1, then a state that records it ran.
fn string_or_exception_producer(
    called: Arc<AtomicBool>,
) -> ValueOrExceptionProducer<'static, String, SomeErrorException> {
    ValueOrExceptionProducer::new(move |sink| {
        state(move |tasks| {
            let s = sink.clone();
            tasks.look_up_or_throw(
                k("A1"),
                |e: &SkyError| e.downcast_ref::<SomeErrorException>().cloned(),
                move |r| match r {
                    Ok(v) => s.set_value(string_of(&v)),
                    Err(e) => s.set_exception(e),
                },
            );
            next(move |_| {
                called.store(true, Ordering::SeqCst);
                done()
            })
        })
    })
}

// Java: src/test/java/com/google/devtools/build/skyframe/StateMachineTest.java:443 StateMachineTest.valueOrExceptionProducer_propagatesValues
#[test]
fn value_or_exception_producer_propagates_values() {
    let tester = tester_with_common_entries();
    let called = Arc::new(AtomicBool::new(false));
    let c = called.clone();
    tester.set_builder("root", move |_, env| {
        let mut producer = string_or_exception_producer(c.clone());
        match producer.try_produce_value(env) {
            Ok(None) => Ok(None),
            Ok(Some(_)) => Ok(Some(DONE_VALUE.to_owned())),
            Err(ProduceError::Interrupted) => Err(ComputeError::Interrupted(Interrupted)),
            Err(ProduceError::Exception(e)) => panic!("Unexpecteded exception: {e}"),
        }
    });
    let ev = tester_evaluator(tester);
    let result = eval(&ev, false, 4, &[k("root")]);
    assert_eq!(
        result.get(&T("root")).as_deref().map(String::as_str),
        Some(DONE_VALUE)
    );
    assert!(called.load(Ordering::SeqCst));
}

// Java: src/test/java/com/google/devtools/build/skyframe/StateMachineTest.java:465 StateMachineTest.valueOrExceptionProducer_propagatesExceptions
#[test]
#[ignore = "its first run expects null (a restart is needed for A1) and its second the exception; Blaze's function runs once and the producer throws at once"]
fn value_or_exception_producer_propagates_exceptions() {}

// Java: src/test/java/com/google/devtools/build/skyframe/StateMachineTest.java:527 StateMachineTest.valueOrExceptionProducer_throwsExceptionsEvenWithIncompleteDeps
#[test]
#[ignore = "primes A2 in a first run that returns null, then expects A1 not to be available in the second run; Blaze's requests compute A1 (no restart)"]
fn value_or_exception_producer_throws_exceptions_even_with_incomplete_deps() {}

/// The exceptions of the two- and three-exception producers (Java `SomeErrorException1..3`).
#[derive(Clone, Debug, PartialEq)]
enum SomeErrorN {
    One(String),
    Two(String),
    Three(String),
}

impl fmt::Display for SomeErrorN {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

/// `StringOrException2Producer` (with `exception3_key`, `StringOrException3Producer`): one
/// lookup per key; an error of key n is exception n; SUCCESS if there is none.
fn string_or_exception_n_producer(
    keys: &'static [&'static str],
) -> ValueOrExceptionProducer<'static, String, SomeErrorN> {
    ValueOrExceptionProducer::new(move |sink| {
        state(move |tasks| {
            for (i, key) in keys.iter().enumerate() {
                let s = sink.clone();
                tasks.look_up_or_throw(
                    k(key),
                    |e: &SkyError| e.downcast_ref::<SomeErrorException>().cloned(),
                    move |r| {
                        if let Err(e) = r {
                            s.set_exception(match i {
                                0 => SomeErrorN::One(e.0),
                                1 => SomeErrorN::Two(e.0),
                                _ => SomeErrorN::Three(e.0),
                            });
                        }
                    },
                );
            }
            next(move |_| {
                if sink.get_exception().is_none() {
                    sink.set_value(SUCCESS_VALUE.to_owned());
                }
                done()
            })
        })
    })
}

fn define_producer_root(
    tester: &Tester,
    make: impl Fn() -> ValueOrExceptionProducer<'static, String, SomeErrorN> + Send + Sync + 'static,
) {
    tester.set_builder("root", move |_, env| {
        let mut producer = make();
        match producer.try_produce_value(env) {
            Ok(None) => Ok(None),
            Ok(Some(v)) => {
                assert_eq!(v, SUCCESS_VALUE);
                Ok(Some(DONE_VALUE.to_owned()))
            }
            Err(ProduceError::Interrupted) => Err(ComputeError::Interrupted(Interrupted)),
            Err(ProduceError::Exception(e)) => panic!("Unexpecteded exception: {e}"),
        }
    });
}

// Java: src/test/java/com/google/devtools/build/skyframe/StateMachineTest.java:606 StateMachineTest.valueOrException2Producer_propagatesValues
#[test]
fn value_or_exception2_producer_propagates_values() {
    let tester = tester_with_common_entries();
    define_producer_root(&tester, || string_or_exception_n_producer(&["A1", "B1"]));
    let ev = tester_evaluator(tester);
    assert_eq!(
        eval(&ev, false, 4, &[k("root")])
            .get(&T("root"))
            .as_deref()
            .map(String::as_str),
        Some(DONE_VALUE)
    );
}

// Java: src/test/java/com/google/devtools/build/skyframe/StateMachineTest.java:627 StateMachineTest.valueOrException2Producer_propagatesExceptions
#[test]
#[ignore = "its first run expects null (a restart is needed) and its second the exception; Blaze's function runs once"]
fn value_or_exception2_producer_propagates_exceptions() {}

/// `StringOrException2ProducerWithSingleLookup`: one lookup of A1 with two exception classes,
/// then a state that sets SUCCESS without an exception and records it ran.
fn string_or_exception2_producer_with_single_lookup(
    called: Arc<AtomicBool>,
) -> ValueOrExceptionProducer<'static, String, SomeErrorN> {
    ValueOrExceptionProducer::new(move |sink| {
        state(move |tasks| {
            let s = sink.clone();
            tasks.look_up_or_throw(
                k("A1"),
                |e: &SkyError| e.downcast_ref::<SomeErrorException>().cloned(),
                move |r| match r {
                    Ok(v) => s.set_value(string_of(&v)),
                    Err(e) => s.set_exception(SomeErrorN::One(e.0)),
                },
            );
            next(move |_| {
                if sink.get_exception().is_none() {
                    sink.set_value(SUCCESS_VALUE.to_owned());
                }
                called.store(true, Ordering::SeqCst);
                done()
            })
        })
    })
}

// Java: src/test/java/com/google/devtools/build/skyframe/StateMachineTest.java:713 StateMachineTest.valueOrException2Producer_singleLookup_propagatesValuesAndInvokesRunAfter
#[test]
fn value_or_exception2_producer_single_lookup_propagates_values_and_invokes_run_after() {
    let tester = tester_with_common_entries();
    let called = Arc::new(AtomicBool::new(false));
    let c = called.clone();
    define_producer_root(&tester, move || {
        string_or_exception2_producer_with_single_lookup(c.clone())
    });
    let ev = tester_evaluator(tester);
    assert_eq!(
        eval(&ev, false, 4, &[k("root")])
            .get(&T("root"))
            .as_deref()
            .map(String::as_str),
        Some(DONE_VALUE)
    );
    assert!(called.load(Ordering::SeqCst));
}

// Java: src/test/java/com/google/devtools/build/skyframe/StateMachineTest.java:736 StateMachineTest.valueOrException2Producer_singleLookup_propagatesExceptionsAndInvokesRunAfter
#[test]
#[ignore = "its first run expects null (a restart is needed) and its second the exception; Blaze's function runs once"]
fn value_or_exception2_producer_single_lookup_propagates_exceptions_and_invokes_run_after() {}

// Java: src/test/java/com/google/devtools/build/skyframe/StateMachineTest.java:818 StateMachineTest.valueOrException3Producer_propagatesValues
#[test]
fn value_or_exception3_producer_propagates_values() {
    let tester = tester_with_common_entries();
    define_producer_root(&tester, || {
        string_or_exception_n_producer(&["A1", "A2", "A3"])
    });
    let ev = tester_evaluator(tester);
    assert_eq!(
        eval(&ev, false, 4, &[k("root")])
            .get(&T("root"))
            .as_deref()
            .map(String::as_str),
        Some(DONE_VALUE)
    );
}

// Java: src/test/java/com/google/devtools/build/skyframe/StateMachineTest.java:862 StateMachineTest.valueOrException3Producer_propagatesExceptions
#[test]
#[ignore = "its first run expects null (a restart is needed) and its second the exception; Blaze's function runs once"]
fn value_or_exception3_producer_propagates_exceptions() {}

// Java: src/test/java/com/google/devtools/build/skyframe/StateMachineTest.java:943 StateMachineTest.valueOrException3Producer_singleLookup_propagatesValues
#[test]
fn value_or_exception3_producer_single_lookup_propagates_values() {
    let tester = tester_with_common_entries();
    let called = Arc::new(AtomicBool::new(false));
    let c = called.clone();
    define_producer_root(&tester, move || {
        string_or_exception2_producer_with_single_lookup(c.clone())
    });
    let ev = tester_evaluator(tester);
    assert_eq!(
        eval(&ev, false, 4, &[k("root")])
            .get(&T("root"))
            .as_deref()
            .map(String::as_str),
        Some(DONE_VALUE)
    );
    assert!(called.load(Ordering::SeqCst));
}

// Java: src/test/java/com/google/devtools/build/skyframe/StateMachineTest.java:966 StateMachineTest.valueOrException3Producer_singleLookup_propagatesExceptionsAndExecuteRunAfter
#[test]
#[ignore = "its first run expects null (a restart is needed) and its second the exception; Blaze's function runs once"]
fn value_or_exception3_producer_single_lookup_propagates_exceptions_and_execute_run_after() {}

// -------------------- Helpers for lookupValue_matrix / lookupErrors_matrix --------------------

/// Java `Exception1` .. `Exception4`.
#[derive(Clone, Debug, PartialEq)]
struct ExceptionN(u8);

impl fmt::Display for ExceptionN {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Exception{}", self.0)
    }
}

impl std::error::Error for ExceptionN {}

/// `OmniSink`: a value or an exception, at most once.
#[derive(Clone, Default)]
struct OmniSink(Arc<Mutex<(Option<String>, Option<ExceptionN>)>>);

impl OmniSink {
    fn accept(&self, r: Result<SkyValue, ExceptionN>) {
        let mut s = self.0.lock();
        assert!(s.0.is_none() && s.1.is_none(), "checkState");
        match r {
            Ok(v) => s.0 = Some(string_of(&v)),
            Err(e) => s.1 = Some(e),
        }
    }
}

/// `LookupType`: a lookup of A1 that handles `exception_count` exception classes (0 for the
/// consumer lookup).
fn new_lookup(exception_count: u8, sink: OmniSink) -> Box<dyn StateMachine<'static>> {
    state(move |tasks| {
        if exception_count == 0 {
            tasks.look_up(k("A1"), move |v| sink.accept(Ok(v)));
        } else {
            tasks.look_up_or_throw(
                k("A1"),
                move |e: &SkyError| {
                    e.downcast_ref::<ExceptionN>()
                        .filter(|x| x.0 <= exception_count)
                        .cloned()
                },
                move |r| sink.accept(r),
            );
        }
        done()
    })
}

/// `BatchPair`: a second lookup in parallel, so the driver's batch path is used.
fn batch_pair(other: Box<dyn StateMachine<'static>>) -> Box<dyn StateMachine<'static>> {
    state(move |tasks| {
        tasks.enqueue(other);
        tasks.look_up(k("B1"), |v| assert_eq!(string_of(&v), "B1"));
        done()
    })
}

fn root_supplier(exception_count: u8, use_batch: bool, sink: OmniSink) -> Factory {
    Arc::new(move || {
        let lookup = new_lookup(exception_count, sink.clone());
        if use_batch {
            batch_pair(lookup)
        } else {
            lookup
        }
    })
}

// Java: src/test/java/com/google/devtools/build/skyframe/StateMachineTest.java:1024 StateMachineTest.lookupValue_matrix
#[test]
fn lookup_value_matrix() {
    for exception_count in 0..=3u8 {
        for use_batch in [false, true] {
            for use_testing_evaluator in [false, true] {
                let tester = tester_with_common_entries();
                let sink = OmniSink::default();
                let factory = root_supplier(exception_count, use_batch, sink.clone());
                if use_testing_evaluator {
                    assert!(run_machine(tester, factory()));
                } else {
                    let _unused = define_root_machine(&tester, factory);
                    let ev = tester_evaluator(tester);
                    // There are no errors in this test so the keepGoing value is arbitrary.
                    assert_eq!(
                        eval(&ev, true, 4, &[k("root")])
                            .get(&T("root"))
                            .as_deref()
                            .map(String::as_str),
                        Some(DONE_VALUE)
                    );
                }
                let s = sink.0.lock();
                assert_eq!(s.0.as_deref(), Some("A1"));
                assert!(s.1.is_none());
            }
        }
    }
}

// Java: src/test/java/com/google/devtools/build/skyframe/StateMachineTest.java:1056 StateMachineTest.lookupErrors_matrix
#[test]
fn lookup_errors_matrix() {
    #[derive(Clone, Copy, Debug)]
    enum EvaluationMode {
        NoKeepGoing,
        KeepGoing,
        TestEvaluator,
    }
    for exception_count in 0..=3u8 {
        for exception_ordinal in 1..=4u8 {
            for use_batch in [false, true] {
                for mode in [
                    EvaluationMode::NoKeepGoing,
                    EvaluationMode::KeepGoing,
                    EvaluationMode::TestEvaluator,
                ] {
                    let what = format!(
                        "lookup {exception_count}, exception {exception_ordinal}, batch {use_batch}, {mode:?}"
                    );
                    let exception = ExceptionN(exception_ordinal);
                    let tester = tester_with_common_entries();
                    let e = exception.clone();
                    tester
                        .unset_constant_value(k("A1"))
                        .set_builder("A1", move |_, _| {
                            Err(SkyFunctionException::persistent(e.clone()).into())
                        });
                    let sink = OmniSink::default();
                    let factory = root_supplier(exception_count, use_batch, sink.clone());
                    let declared = exception_ordinal <= exception_count;
                    let keep_going = match mode {
                        EvaluationMode::TestEvaluator => {
                            assert!(!run_machine(tester, factory()), "{what}");
                            let s = sink.0.lock();
                            if declared {
                                // Declared exception is captured.
                                assert_eq!(s.1.as_ref(), Some(&exception), "{what}");
                            } else {
                                // Undeclared exception is not handled.
                                assert!(s.1.is_none(), "{what}");
                            }
                            continue;
                        }
                        EvaluationMode::KeepGoing => true,
                        EvaluationMode::NoKeepGoing => false,
                    };
                    let _unused = define_root_machine(&tester, factory);
                    let ev = tester_evaluator(tester);
                    let result = eval(&ev, keep_going, 4, &[k("root")]);
                    let s = sink.0.lock();
                    assert!(s.0.is_none(), "{what}");
                    if !declared {
                        // The exception was not handled.
                        assert!(s.1.is_none(), "{what}");
                        assert!(result.get(&T("root")).is_none(), "{what}");
                        has_singleton_error_that(&result);
                        continue;
                    }
                    assert_eq!(s.1.as_ref(), Some(&exception), "{what}");
                    if keep_going {
                        // The error is completely handled.
                        assert_eq!(
                            result.get(&T("root")).as_deref().map(String::as_str),
                            Some(DONE_VALUE),
                            "{what}"
                        );
                        continue;
                    }
                    has_singleton_error_that(&result);
                    assert!(result.get(&T("root")).is_none(), "{what}");
                }
            }
        }
    }
}

// Java: src/test/java/com/google/devtools/build/skyframe/StateMachineTest.java:1482 StateMachineTest.test_multipleStateMachinesInParallelDriver
#[test]
#[ignore = "drives three machines on four threads through ConcurrentSkyFunctionEnvironment, which is not ported (GlobsFunction's state machines run on the function's thread, environment.rs)"]
fn test_multiple_state_machines_in_parallel_driver() {}

/// A driver whose machine needs no lookup is done at once.
#[test]
fn driver_without_lookups_is_done_at_once() {
    let ran = Rc::new(std::cell::Cell::new(false));
    let r = ran.clone();
    let mut driver = Driver::new(state(
        move |_tasks: &mut Tasks<'_, 'static>| -> Result<Next<'static>, Interrupted> {
            r.set(true);
            done()
        },
    ));
    let mut env = crate::state::EnvironmentForUtilities::new(|_| None);
    assert!(driver.drive(&mut env).unwrap());
    assert!(ran.get());
}

use std::rc::Rc;
