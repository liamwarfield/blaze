//! The stall gate (`crate::stall_gate`): Java's `MultiExecutorQueueVisitor` queue of stallable
//! keys, in the blocking engine. No Java test exercises the queue; these check that a stalled
//! computation waits for the go-ahead without holding back the other roots, and that it is let
//! go without running when the go-ahead can no longer come.

use super::*;
use crate::stall_gate::{StallGate, StallGateState};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Stalled(u32);
impl Key for Stalled {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("STALL_TEST_STALLED");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
    const STALLABLE: bool = true;
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Root(u32);
impl Key for Root {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("STALL_TEST_ROOT");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
}

/// Root 0 requests a stallable key; root 1 gives the go-ahead (as the last analysis to conclude
/// does). With one thread the stalled root must hand root 1 on, or the evaluation never ends.
#[test]
fn stalled_key_waits_for_the_go_ahead_and_the_other_roots_go_on() {
    let gate = StallGate::new();
    let state_seen = Arc::new(Mutex::new(None));
    let ev = EvaluatorBuilder::new()
        .typed_function::<Root, _>({
            let gate = gate.clone();
            move |k, env| {
                if k.0 == 1 {
                    gate.go_ahead();
                    return Ok(Some("opened".to_owned()));
                }
                let Some(v) = env.get_value(Stalled(0))? else {
                    return Ok(None);
                };
                Ok(Some(format!("root({v})")))
            }
        })
        .typed_function::<Stalled, _>({
            let gate = gate.clone();
            let state_seen = state_seen.clone();
            move |_, _| {
                *state_seen.lock() = Some(gate.state());
                Ok(Some("stalled".to_owned()))
            }
        })
        .build();
    let ctx = EvaluationContext {
        parallelism: 1,
        stall_gate: Some(gate.clone()),
        ..EvaluationContext::default()
    };
    let r = ev
        .evaluate(&[SkyKey::new(Root(0)), SkyKey::new(Root(1))], &ctx)
        .unwrap();
    assert_eq!(&*r.get(&Root(0)).unwrap(), "root(stalled)");
    assert_eq!(&*r.get(&Root(1)).unwrap(), "opened");
    assert_eq!(*state_seen.lock(), Some(StallGateState::Open));
}

/// Without a gate nothing stalls.
#[test]
fn without_a_gate_a_stallable_key_runs_at_once() {
    let ev = EvaluatorBuilder::new()
        .typed_function::<Root, _>(|_, env| {
            let Some(v) = env.get_value(Stalled(0))? else {
                return Ok(None);
            };
            Ok(Some((*v).clone()))
        })
        .typed_function::<Stalled, _>(|_, _| Ok(Some("ran".to_owned())))
        .build();
    let ctx = EvaluationContext {
        parallelism: 1,
        ..EvaluationContext::default()
    };
    let r = ev.evaluate(&[SkyKey::new(Root(0))], &ctx).unwrap();
    assert_eq!(&*r.get(&Root(0)).unwrap(), "ran");
}

/// Without keep_going, the first error stops the evaluation; a stalled computation is let go
/// without running (Java: its queued runnable never runs).
#[test]
fn an_aborting_evaluation_lets_the_stalled_key_go_without_running_it() {
    let gate = StallGate::new();
    let stalled_runs = Arc::new(AtomicUsize::new(0));
    let ev = EvaluatorBuilder::new()
        .typed_function::<Root, _>(move |k, env| {
            if k.0 == 1 {
                return Err(
                    SkyFunctionException::persistent(SomeErrorException("bad".into())).into(),
                );
            }
            let Some(v) = env.get_value(Stalled(0))? else {
                return Ok(None);
            };
            Ok(Some((*v).clone()))
        })
        .typed_function::<Stalled, _>({
            let stalled_runs = stalled_runs.clone();
            move |_, _| {
                stalled_runs.fetch_add(1, Ordering::SeqCst);
                Ok(Some("ran".to_owned()))
            }
        })
        .build();
    let ctx = EvaluationContext {
        keep_going: false,
        parallelism: 1,
        stall_gate: Some(gate.clone()),
        ..EvaluationContext::default()
    };
    let r = ev
        .evaluate(&[SkyKey::new(Root(0)), SkyKey::new(Root(1))], &ctx)
        .unwrap();
    assert!(r.has_error());
    assert!(r.get_error(&SkyKey::new(Root(1))).is_some());
    assert_eq!(stalled_runs.load(Ordering::SeqCst), 0);
    // No go-ahead was given; the threads that end after the abort make the evaluation quiescent,
    // which lets the waiter go (Released) if the abort did not reach it first.
    assert_ne!(gate.state(), StallGateState::Open);
}

// -------------------------------------------------------------------------------------------
// Evaluations that must end although no go-ahead comes (review of incremental builds round 3,
// S1-F: a server's second build with the same `--invocation_id` hung in `StallGate::wait`).

/// Runs `f` on a thread and fails the test if it has not returned after `seconds`. The stall
/// gate's watchdog is lowered below `seconds`, so that a gate waiter of a hung evaluation panics
/// with the evaluation's activity first; at the timeout the activity of every evaluation of the
/// process after its last transition and the stacks of all threads (`eu-stack`) are printed.
fn within<T: Send + 'static>(seconds: u64, f: impl FnOnce() -> T + Send + 'static) -> T {
    *crate::evaluator::WATCHDOG_FOR_TESTING.lock() =
        Some(Duration::from_secs(seconds.saturating_sub(15).max(1)));
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    match rx.recv_timeout(Duration::from_secs(seconds)) {
        Ok(v) => v,
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
            let activity: Vec<String> = crate::evaluator::ACTIVITY_FOR_TESTING
                .lock()
                .values()
                .cloned()
                .collect();
            eprintln!("STALL-GATE-HANG activity:\n{}", activity.join("\n"));
            match std::process::Command::new("eu-stack")
                .args(["-p", &std::process::id().to_string()])
                .output()
            {
                Ok(out) => eprintln!(
                    "STALL-GATE-HANG stacks:\n{}{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                ),
                Err(e) => eprintln!("STALL-GATE-HANG eu-stack: {e}"),
            }
            panic!("the evaluation did not end within {seconds} s")
        }
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
            panic!("the evaluation panicked (see above)")
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Input(&'static str);
impl Key for Input {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("STALL_TEST_INPUT");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Nonhermetic;
    fn values_equal(old: &String, new: &String) -> bool {
        old == new
    }
}

/// A root that depends first on `Input("id")` (Java's `BUILD_ID` of a `BuildDriverKey`), then on
/// the stallable `Stalled(0)`, which reads `Input("src")`.
fn driver_like_evaluator(stalled_runs: Arc<AtomicUsize>) -> Evaluator {
    EvaluatorBuilder::new()
        .typed_function::<Root, _>(|_, env| {
            let Some(id) = env.get_value(Input("id"))? else {
                return Ok(None);
            };
            let Some(v) = env.get_value(Stalled(0))? else {
                return Ok(None);
            };
            Ok(Some(format!("{id}:{v}")))
        })
        .typed_function::<Stalled, _>(move |_, env| {
            stalled_runs.fetch_add(1, Ordering::SeqCst);
            let Some(src) = env.get_value(Input("src"))? else {
                return Ok(None);
            };
            Ok(Some((*src).clone()))
        })
        .inject(Input("id"), "u".to_owned())
        .inject(Input("src"), "1".to_owned())
        .build()
}

/// No roots: nothing is computed, nothing waits.
#[test]
fn a_gate_with_zero_roots_ends() {
    let r = within(60, || {
        let ev = EvaluatorBuilder::new().build();
        let ctx = EvaluationContext {
            stall_gate: Some(StallGate::new()),
            ..EvaluationContext::default()
        };
        ev.evaluate(&[], &ctx).map(|r| r.has_error())
    });
    assert_eq!(r, Ok(false));
}

/// Every root is done in the kept graph (nothing changed): a closed gate is never reached.
#[test]
fn a_gate_with_all_roots_already_done_ends() {
    let stalled_runs = Arc::new(AtomicUsize::new(0));
    let runs = stalled_runs.clone();
    let value = within(60, move || {
        let ev = driver_like_evaluator(runs);
        let open = StallGate::new();
        open.go_ahead();
        let first = EvaluationContext {
            stall_gate: Some(open),
            ..EvaluationContext::default()
        };
        ev.evaluate(&[SkyKey::new(Root(0))], &first).unwrap();
        let second = EvaluationContext {
            stall_gate: Some(StallGate::new()),
            ..EvaluationContext::default()
        };
        let r = ev.evaluate(&[SkyKey::new(Root(0))], &second).unwrap();
        r.get(&Root(0)).map(|v| (*v).clone())
    });
    assert_eq!(value.as_deref(), Some("u:1"));
    assert_eq!(stalled_runs.load(Ordering::SeqCst), 1);
}

/// The second evaluation over a kept graph, with the first dep of the root unchanged and the
/// input under the stallable key changed: the root is checked dep by dep without running its
/// function, reaches the stallable key, and nothing can give the go-ahead. Java's evaluation
/// quiesces with the queued runnable never run; here the waiter is let go without running and
/// the evaluation ends (the root stays not done).
#[test]
fn a_second_evaluation_on_a_kept_graph_ends_without_the_go_ahead() {
    let stalled_runs = Arc::new(AtomicUsize::new(0));
    let runs = stalled_runs.clone();
    let (has_value, gate_state) = within(60, move || {
        let ev = driver_like_evaluator(runs);
        let open = StallGate::new();
        open.go_ahead();
        let first = EvaluationContext {
            parallelism: 2,
            stall_gate: Some(open),
            ..EvaluationContext::default()
        };
        ev.evaluate(&[SkyKey::new(Root(0))], &first).unwrap();
        ev.inject(Input("src"), "2".to_owned());
        let gate = StallGate::new();
        let second = EvaluationContext {
            parallelism: 2,
            stall_gate: Some(gate.clone()),
            ..EvaluationContext::default()
        };
        // `Input("id")` is a root that is done, as the workspace status artifacts are among
        // the roots of the merged evaluation (with every root not done and no cycle the result
        // would be empty, which Java's `constructResult` rejects too).
        let r = ev
            .evaluate(&[SkyKey::new(Root(0)), SkyKey::new(Input("id"))], &second)
            .unwrap();
        (r.get(&Root(0)).is_some(), gate.state())
    });
    assert!(!has_value);
    assert_eq!(gate_state, StallGateState::Released);
    // The first evaluation ran it once; the second never did.
    assert_eq!(stalled_runs.load(Ordering::SeqCst), 1);
}

/// An evaluation aborted (first error, no keep_going) before any analysis concludes: the
/// stalled key is let go without running, also with more than one thread.
#[test]
fn an_evaluation_aborted_before_any_key_concludes_ends() {
    let stalled_runs = Arc::new(AtomicUsize::new(0));
    let runs = stalled_runs.clone();
    let has_error = within(60, move || {
        let ev = EvaluatorBuilder::new()
            .typed_function::<Root, _>(|k, env| {
                if k.0 == 1 {
                    // Fail only once root 0 waits at the gate.
                    std::thread::sleep(Duration::from_millis(100));
                    return Err(
                        SkyFunctionException::persistent(SomeErrorException("bad".into())).into(),
                    );
                }
                let Some(v) = env.get_value(Stalled(0))? else {
                    return Ok(None);
                };
                Ok(Some((*v).clone()))
            })
            .typed_function::<Stalled, _>(move |_, _| {
                runs.fetch_add(1, Ordering::SeqCst);
                Ok(Some("ran".to_owned()))
            })
            .build();
        let ctx = EvaluationContext {
            keep_going: false,
            parallelism: 4,
            stall_gate: Some(StallGate::new()),
            ..EvaluationContext::default()
        };
        ev.evaluate(&[SkyKey::new(Root(0)), SkyKey::new(Root(1))], &ctx)
            .unwrap()
            .has_error()
    });
    assert!(has_error);
    assert_eq!(stalled_runs.load(Ordering::SeqCst), 0);
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Shared(u32);
impl Key for Shared {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("STALL_TEST_SHARED");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
}

/// A thread that a finished node woke but that has not yet taken its compute permit back is not
/// parked: while it is held there (an injected delay of a second), the evaluation is not
/// quiescent, so the stalled key is not let go, and it runs once that thread gives the go-ahead.
/// Root 2 computes `Shared` slowly; root 0 waits for it, then gives the go-ahead; root 1's
/// stallable key waits at the gate. When root 2's thread ends no thread runs and no root is
/// left, but root 0's wait is satisfied. (A rule that decides by time, such as "no permit held
/// and no node finished for 200 ms", lets the stalled key go here and skips it.)
#[test]
fn a_woken_thread_without_its_permit_keeps_the_gate_closed() {
    let stalled_runs = Arc::new(AtomicUsize::new(0));
    let runs = stalled_runs.clone();
    *crate::evaluator::WAKE_DELAY_FOR_TESTING.lock() =
        Some((Shared::FUNCTION, Duration::from_secs(1)));
    let gate = StallGate::new();
    let g = gate.clone();
    let (values, gate_state) = within(60, move || {
        let ev = EvaluatorBuilder::new()
            .typed_function::<Root, _>({
                let gate = g.clone();
                move |k, env| match k.0 {
                    2 => {
                        let Some(v) = env.get_value(Shared(0))? else {
                            return Ok(None);
                        };
                        Ok(Some((*v).clone()))
                    }
                    0 => {
                        // Root 2's thread claims `Shared` first.
                        std::thread::sleep(Duration::from_millis(100));
                        let Some(v) = env.get_value(Shared(0))? else {
                            return Ok(None);
                        };
                        gate.go_ahead();
                        Ok(Some((*v).clone()))
                    }
                    _ => {
                        let Some(v) = env.get_value(Stalled(0))? else {
                            return Ok(None);
                        };
                        Ok(Some((*v).clone()))
                    }
                }
            })
            .typed_function::<Shared, _>(|_, _| {
                std::thread::sleep(Duration::from_millis(400));
                Ok(Some("shared".to_owned()))
            })
            .typed_function::<Stalled, _>(move |_, _| {
                runs.fetch_add(1, Ordering::SeqCst);
                Ok(Some("stalled".to_owned()))
            })
            .build();
        let ctx = EvaluationContext {
            keep_going: true,
            parallelism: 3,
            stall_gate: Some(g.clone()),
            ..EvaluationContext::default()
        };
        let r = ev
            .evaluate(
                &[
                    SkyKey::new(Root(2)),
                    SkyKey::new(Root(0)),
                    SkyKey::new(Root(1)),
                ],
                &ctx,
            )
            .unwrap();
        (
            [0, 1, 2].map(|i| r.get(&Root(i)).map(|v| (*v).clone())),
            g.state(),
        )
    });
    *crate::evaluator::WAKE_DELAY_FOR_TESTING.lock() = None;
    assert_eq!(gate_state, StallGateState::Open);
    assert_eq!(
        stalled_runs.load(Ordering::SeqCst),
        1,
        "the stalled key was skipped"
    );
    assert_eq!(
        values,
        [
            Some("shared".to_owned()),
            Some("stalled".to_owned()),
            Some("shared".to_owned())
        ]
    );
    drop(gate);
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Requester(u32);
impl Key for Requester {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("STALL_TEST_REQUESTER");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
}

/// An evaluation whose stallable `Stalled(0)` is let go without the go-ahead (it goes
/// quiescent: no go-ahead is ever given). `Requester(0)` claims it and waits at the gate; when
/// the key ends undone (`Aborted`, the evaluation not aborting) its function gets nothing and
/// returns null, and the engine finds the dep undone when it registers the function's requested
/// deps (`undone_dep`). `Requester(1)` asks for the key directly a little later and waits for its
/// owner. Both requesters end not done (as Java's queued runnables that never run leave their
/// parents), the evaluation ends, and nothing waits or panics. `Input("id")` is a done root (the
/// workspace status artifacts' role).
fn released_stallable_key_evaluation() -> (EvaluationResult, StallGateState, usize) {
    let stalled_runs = Arc::new(AtomicUsize::new(0));
    let runs = stalled_runs.clone();
    let ev = EvaluatorBuilder::new()
        .typed_function::<Requester, _>(|k, env| match k.0 {
            0 => {
                let Some(v) = env.get_value(Stalled(0))? else {
                    return Ok(None);
                };
                Ok(Some((*v).clone()))
            }
            _ => {
                std::thread::sleep(Duration::from_millis(100));
                let Some(v) = env.get_value(Stalled(0))? else {
                    return Ok(None);
                };
                Ok(Some((*v).clone()))
            }
        })
        .typed_function::<Stalled, _>(move |_, _| {
            runs.fetch_add(1, Ordering::SeqCst);
            Ok(Some("ran".to_owned()))
        })
        .inject(Input("id"), "u".to_owned())
        .build();
    let gate = StallGate::new();
    let ctx = EvaluationContext {
        keep_going: false,
        parallelism: 4,
        stall_gate: Some(gate.clone()),
        ..EvaluationContext::default()
    };
    let r = ev
        .evaluate(
            &[
                SkyKey::new(Requester(0)),
                SkyKey::new(Requester(1)),
                SkyKey::new(Input("id")),
            ],
            &ctx,
        )
        .unwrap();
    (r, gate.state(), stalled_runs.load(Ordering::SeqCst))
}

/// At registration: `Requester(0)`, whose own request claimed the key, finds it undone when its
/// requested deps are registered, and ends not done.
#[test]
fn a_released_stallable_key_found_at_registration_ends_its_requester_not_done() {
    let (r, state, runs) = within(60, released_stallable_key_evaluation);
    assert_eq!(state, StallGateState::Released);
    assert_eq!(runs, 0, "a released stallable key must not run");
    assert!(r.get(&Requester(0)).is_none());
    assert!(!r.has_error());
    assert_eq!(
        r.get(&Input("id")).map(|v| (*v).clone()).as_deref(),
        Some("u")
    );
}

/// Through a direct request: `Requester(1)` asked for the key while another thread owned it,
/// waited, got its undone outcome, and ends not done.
#[test]
fn a_released_stallable_key_ends_a_direct_requester_not_done() {
    let (r, state, runs) = within(60, released_stallable_key_evaluation);
    assert_eq!(state, StallGateState::Released);
    assert_eq!(runs, 0);
    assert!(r.get(&Requester(1)).is_none());
    assert!(!r.has_error());
}

// -------------------------------------------------------------------------------------------
// A stalled thread's roots are taken by a root worker that the stalled thread does not join
// (exec-6, hang of this module under load: the stalled thread joined the thread it had handed
// its roots to before it published the stalled key's outcome; a handed-on root that needed the
// key waited for that outcome, the stalled thread for the root's thread).

/// With one root worker, `Requester(0)` stalls on `Stalled(0)` while `Requester(1)` is still
/// queued, so the roots go to another worker, which asks for `Stalled(0)` too and waits for its
/// owner. No go-ahead comes: the key is let go undone, both requesters end not done. (Without
/// `keep_going` and with a done root `Input("id")`, as `released_stallable_key_evaluation`: the
/// evaluation ends without the cycle check of undone roots, and with a result.)
#[test]
fn a_handed_on_root_that_needs_the_released_stalled_key_ends() {
    let stalled_runs = Arc::new(AtomicUsize::new(0));
    let runs = stalled_runs.clone();
    let (r, state) = within(60, move || {
        let ev = EvaluatorBuilder::new()
            .typed_function::<Requester, _>(|_, env| {
                let Some(v) = env.get_value(Stalled(0))? else {
                    return Ok(None);
                };
                Ok(Some((*v).clone()))
            })
            .typed_function::<Stalled, _>(move |_, _| {
                runs.fetch_add(1, Ordering::SeqCst);
                Ok(Some("ran".to_owned()))
            })
            .inject(Input("id"), "u".to_owned())
            .build();
        let gate = StallGate::new();
        let ctx = EvaluationContext {
            keep_going: false,
            parallelism: 1,
            stall_gate: Some(gate.clone()),
            ..EvaluationContext::default()
        };
        let r = ev
            .evaluate(
                &[
                    SkyKey::new(Requester(0)),
                    SkyKey::new(Requester(1)),
                    SkyKey::new(Input("id")),
                ],
                &ctx,
            )
            .unwrap();
        (r, gate.state())
    });
    assert_eq!(state, StallGateState::Released);
    assert_eq!(stalled_runs.load(Ordering::SeqCst), 0);
    assert!(r.get(&Requester(0)).is_none());
    assert!(r.get(&Requester(1)).is_none());
    assert!(!r.has_error());
    assert_eq!(
        r.get(&Input("id")).map(|v| (*v).clone()).as_deref(),
        Some("u")
    );
}

/// As above, but the handed-on root gives the go-ahead before it asks for the stalled key: the
/// key runs once, and both roots get its value. (A root that needs a key on the stalled thread's
/// stack, here `Root(0)` itself through `Root(2)`, is served the same way.)
#[test]
fn a_handed_on_root_gets_the_stalled_key_after_its_go_ahead() {
    let stalled_runs = Arc::new(AtomicUsize::new(0));
    let runs = stalled_runs.clone();
    let gate = StallGate::new();
    let g = gate.clone();
    let values = within(60, move || {
        let ev = EvaluatorBuilder::new()
            .typed_function::<Root, _>({
                let gate = g.clone();
                move |k, env| match k.0 {
                    0 => {
                        let Some(v) = env.get_value(Stalled(0))? else {
                            return Ok(None);
                        };
                        Ok(Some((*v).clone()))
                    }
                    1 => {
                        gate.go_ahead();
                        let Some(v) = env.get_value(Stalled(0))? else {
                            return Ok(None);
                        };
                        Ok(Some((*v).clone()))
                    }
                    _ => {
                        let Some(v) = env.get_value(Root(0))? else {
                            return Ok(None);
                        };
                        Ok(Some(format!("via root 0: {v}")))
                    }
                }
            })
            .typed_function::<Stalled, _>(move |_, _| {
                runs.fetch_add(1, Ordering::SeqCst);
                Ok(Some("stalled".to_owned()))
            })
            .build();
        let ctx = EvaluationContext {
            keep_going: true,
            parallelism: 1,
            stall_gate: Some(g.clone()),
            ..EvaluationContext::default()
        };
        let r = ev
            .evaluate(
                &[
                    SkyKey::new(Root(0)),
                    SkyKey::new(Root(2)),
                    SkyKey::new(Root(1)),
                ],
                &ctx,
            )
            .unwrap();
        [0, 1, 2].map(|i| r.get(&Root(i)).map(|v| (*v).clone()))
    });
    assert_eq!(gate.state(), StallGateState::Open);
    assert_eq!(stalled_runs.load(Ordering::SeqCst), 1);
    assert_eq!(
        values,
        [
            Some("stalled".to_owned()),
            Some("stalled".to_owned()),
            Some("via root 0: stalled".to_owned())
        ]
    );
}

/// The watchdog (review of incremental builds round 4, S4): a gate waiter that sees neither a
/// running thread nor a finished node for the watchdog's time although the evaluation is not
/// quiescent (the exact rule rules this out; here its release is disabled) crashes the evaluation
/// instead of panicking on its own thread: the stalled key ends `Aborted` with an outcome,
/// `Root(0)`'s thread is not left waiting, and `evaluate` rethrows the crash with the activity.
#[test]
fn the_watchdog_crashes_the_evaluation_and_ends_the_stalled_key() {
    let stalled_runs = Arc::new(AtomicUsize::new(0));
    let runs = stalled_runs.clone();
    let message = within(60, move || {
        let ev = EvaluatorBuilder::new()
            .typed_function::<Root, _>(|k, env| match k.0 {
                0 => {
                    let Some(v) = env.get_value(Stalled(0))? else {
                        return Ok(None);
                    };
                    Ok(Some((*v).clone()))
                }
                _ => Ok(Some("done".to_owned())),
            })
            .typed_function::<Stalled, _>(move |_, _| {
                runs.fetch_add(1, Ordering::SeqCst);
                Ok(Some("ran".to_owned()))
            })
            .build();
        let gate = StallGate::new();
        *gate.watchdog_for_testing.lock() = Some(Duration::from_millis(500));
        gate.release_disabled_for_testing
            .store(true, Ordering::SeqCst);
        let ctx = EvaluationContext {
            keep_going: false,
            parallelism: 2,
            stall_gate: Some(gate),
            ..EvaluationContext::default()
        };
        let crash = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            ev.evaluate(&[SkyKey::new(Root(0)), SkyKey::new(Root(1))], &ctx)
        }))
        .expect_err("the evaluation must rethrow the watchdog's crash");
        crash
            .downcast_ref::<String>()
            .cloned()
            .unwrap_or_else(|| "<not a string>".to_owned())
    });
    assert!(
        message
            .contains("stall gate: no progress for 500ms although the evaluation is not quiescent"),
        "{message}"
    );
    assert_eq!(stalled_runs.load(Ordering::SeqCst), 0);
}

/// Review round 5, R5-4: a node that runs longer than the watchdog's time while a key is
/// stalled is a valid build, not a crash. `Root(1)` takes three watchdog periods before it gives
/// the go-ahead; the stalled key then runs and both roots end with values.
#[test]
fn a_node_slower_than_the_watchdog_does_not_crash_the_evaluation() {
    let gate = StallGate::new();
    let g = gate.clone();
    let values = within(60, move || {
        let ev = EvaluatorBuilder::new()
            .typed_function::<Root, _>({
                let gate = g.clone();
                move |k, env| match k.0 {
                    0 => {
                        let Some(v) = env.get_value(Stalled(0))? else {
                            return Ok(None);
                        };
                        Ok(Some((*v).clone()))
                    }
                    _ => {
                        std::thread::sleep(Duration::from_millis(1500));
                        gate.go_ahead();
                        Ok(Some("slow".to_owned()))
                    }
                }
            })
            .typed_function::<Stalled, _>(|_, _| Ok(Some("ran".to_owned())))
            .build();
        *g.watchdog_for_testing.lock() = Some(Duration::from_millis(500));
        let ctx = EvaluationContext {
            keep_going: false,
            parallelism: 2,
            stall_gate: Some(g.clone()),
            ..EvaluationContext::default()
        };
        let r = ev
            .evaluate(&[SkyKey::new(Root(0)), SkyKey::new(Root(1))], &ctx)
            .unwrap();
        [0, 1].map(|i| r.get(&Root(i)).map(|v| (*v).clone()))
    });
    assert_eq!(gate.state(), StallGateState::Open);
    assert_eq!(values, [Some("ran".to_owned()), Some("slow".to_owned())]);
}

// -------------------------------------------------------------------------------------------
// Review of incremental builds round 5, R5-1: with many roots, threads parked on a shared node
// must not start root workers that keep the thread cap reserved, or the batch helpers of the
// thread at work are never had and its batch runs one key at a time.

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Leaf(u32);
impl Key for Leaf {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("STALL_TEST_LEAF");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
}

/// Gate open from the start (`--experimental_skymeld_analysis_overlap_percentage=100`, the
/// default), 30 roots that all need `Shared(0)`, 4 compute permits, a cap of 8 threads.
/// `Shared(0)` waits until the other roots are parked on it, then asks for two leaves in one
/// batch; each leaf waits (30 s at most) for the other to start. Counts, not times: no more
/// threads run the roots than the permits allow (no key stalls, so a parked root does not start
/// another worker while a thread runs), and the two leaves were in flight at once (the batch got
/// a helper under the cap).
#[test]
fn parked_roots_leave_the_batch_helpers_their_threads() {
    use parking_lot::Condvar;
    use std::collections::HashSet;
    let root_threads: Arc<Mutex<HashSet<std::thread::ThreadId>>> = Arc::default();
    let parked_roots = Arc::new(AtomicUsize::new(0));
    let rendezvous: Arc<(Mutex<usize>, Condvar)> = Arc::default();
    let met = Arc::new(AtomicUsize::new(0));
    let gate = StallGate::new();
    gate.go_ahead();
    let (root_thread_count, values_ok) = within(120, {
        let root_threads = root_threads.clone();
        let parked_roots = parked_roots.clone();
        let rendezvous = rendezvous.clone();
        let met = met.clone();
        let gate = gate.clone();
        move || {
            let ev = EvaluatorBuilder::new()
                .typed_function::<Root, _>({
                    let root_threads = root_threads.clone();
                    let parked_roots = parked_roots.clone();
                    move |_, env| {
                        root_threads.lock().insert(std::thread::current().id());
                        parked_roots.fetch_add(1, Ordering::SeqCst);
                        let Some(v) = env.get_value(Shared(0))? else {
                            return Ok(None);
                        };
                        Ok(Some((*v).clone()))
                    }
                })
                .typed_function::<Shared, _>({
                    let parked_roots = parked_roots.clone();
                    move |_, env| {
                        // Until the roots the permits allow have asked for this key.
                        let deadline = std::time::Instant::now() + Duration::from_secs(30);
                        while parked_roots.load(Ordering::SeqCst) < 4
                            && std::time::Instant::now() < deadline
                        {
                            std::thread::sleep(Duration::from_millis(10));
                        }
                        let keys = [SkyKey::new(Leaf(0)), SkyKey::new(Leaf(1))];
                        let values = env.get_values_and_exceptions(&keys)?;
                        if env.values_missing() {
                            return Ok(None);
                        }
                        let _ = values;
                        Ok(Some("shared".to_owned()))
                    }
                })
                .typed_function::<Leaf, _>({
                    let rendezvous = rendezvous.clone();
                    let met = met.clone();
                    move |_, _| {
                        let (arrived, cv) = &*rendezvous;
                        let mut arrived = arrived.lock();
                        *arrived += 1;
                        cv.notify_all();
                        let deadline = std::time::Instant::now() + Duration::from_secs(30);
                        while *arrived < 2 && std::time::Instant::now() < deadline {
                            cv.wait_until(&mut arrived, deadline);
                        }
                        if *arrived >= 2 {
                            met.fetch_add(1, Ordering::SeqCst);
                        }
                        Ok(Some("leaf".to_owned()))
                    }
                })
                .build();
            let ctx = EvaluationContext {
                keep_going: true,
                parallelism: 4,
                max_threads: 8,
                stall_gate: Some(gate.clone()),
                ..EvaluationContext::default()
            };
            let roots: Vec<SkyKey> = (0..30).map(|i| SkyKey::new(Root(i))).collect();
            let r = ev.evaluate(&roots, &ctx).unwrap();
            let values_ok =
                (0..30).all(|i| r.get(&Root(i)).map(|v| (*v).clone()).as_deref() == Some("shared"));
            (root_threads.lock().len(), values_ok)
        }
    });
    assert!(values_ok, "every root has the shared value");
    assert!(
        root_thread_count <= 4,
        "{root_thread_count} threads ran the roots: parked roots started root workers"
    );
    assert_eq!(
        met.load(Ordering::SeqCst),
        2,
        "the batch's two leaves were not in flight at once: the batch got no helper"
    );
}

// -------------------------------------------------------------------------------------------
// Restart plan erratum 14 (5-stall): a stallable key's task handed to the executor waits in the
// executor's stall queue without a thread (Java: MultiExecutorQueueVisitor.java:100-111, launched
// on the go-ahead at :149-158), counted as stalled, and is dropped unrun when the evaluation is
// quiescent without the go-ahead.

/// A stallable execution-phase key (Java's target and aspect completion keys).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Completion(u32);
impl Key for Completion {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("STALL_TEST_COMPLETION");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
    const STALLABLE: bool = true;
    const EXECUTION_PHASE: bool = true;
}

/// A regular key that asks for a completion key (Java's `BuildDriverKey`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Driver(u32);
impl Key for Driver {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("STALL_TEST_DRIVER");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
}

/// An execution-phase key that is not stallable (an action).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Action(u32);
impl Key for Action {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("STALL_TEST_ACTION");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
    const EXECUTION_PHASE: bool = true;
}

/// A restartable stallable execution-phase key, and a restartable regular key that asks for it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct RCompletion(u32);
impl Key for RCompletion {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("STALL_TEST_R_COMPLETION");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
    const STALLABLE: bool = true;
    const EXECUTION_PHASE: bool = true;
}
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct RDriver(u32);
impl Key for RDriver {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("STALL_TEST_R_DRIVER");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
}

/// The merged evaluation's executor: a regular pool, a CPU-heavy pool and an execution pool
/// (QuiescingExecutorsImpl.java:148-165), the execution pool returned for its measurements.
fn merged_executor(
    regular: usize,
    execution: usize,
) -> (
    Arc<blaze_util::concurrent::multi_executor_queue_visitor::MultiExecutorQueueVisitor>,
    Arc<blaze_util::concurrent::fork_join_pool::ForkJoinPool>,
) {
    use blaze_util::concurrent::abstract_queue_visitor::ExceptionHandlingMode;
    use blaze_util::concurrent::multi_executor_queue_visitor::MultiExecutorQueueVisitor;
    use blaze_util::concurrent::named_fork_join_pool::new_named_pool;
    let execution_pool = new_named_pool("stall5-execution", execution);
    let executor = Arc::new(
        MultiExecutorQueueVisitor::create_with_execution_phase_executor_service(
            new_named_pool("stall5-regular", regular),
            new_named_pool("stall5-cpu-heavy", 1),
            Some(execution_pool.clone()),
            ExceptionHandlingMode::FailFast,
            Arc::new(ParallelEvaluatorErrorClassifier::instance()),
        ),
    );
    (executor, execution_pool)
}

/// The go-ahead as the product gives it (SkyframeBuildView.java:722): the gate, then the launch
/// of the queued tasks.
fn give_go_ahead(
    gate: &StallGate,
    executor: &blaze_util::concurrent::multi_executor_queue_visitor::MultiExecutorQueueVisitor,
) {
    use blaze_util::concurrent::multi_thread_pools_quiescing_executor::MultiThreadPoolsQuiescingExecutor;
    gate.go_ahead();
    executor.launch_queued_up_execution_phase_tasks();
}

fn context_with(
    executor: Arc<blaze_util::concurrent::multi_executor_queue_visitor::MultiExecutorQueueVisitor>,
    gate: &Arc<StallGate>,
    keep_going: bool,
    max_threads: usize,
) -> EvaluationContext {
    EvaluationContext {
        keep_going,
        parallelism: 2,
        max_threads,
        executor: Some(executor),
        stall_gate: Some(gate.clone()),
        ..EvaluationContext::default()
    }
}

/// The library whose actions every completion key needs (exec-6's `L`): an execution-phase key
/// that asks for its actions in one batch.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Lib;
impl Key for Lib {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("STALL_TEST_LIB");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
    const EXECUTION_PHASE: bool = true;
}

/// exec-6's skymeld overlap-0 finding, in small. `DRIVERS` drivers of the regular pool each hand
/// a stallable completion key to the execution pool (`Run::compute_in_pool`); the last driver to
/// start gives the go-ahead. Each completion key needs `Lib`, which asks for its `ACTIONS` actions
/// in one batch (execution pool of `EXECUTION` threads). Under a thread cap that the waiting
/// drivers, the waiting completion keys and `EXECUTION` workers fit in, the actions run
/// `EXECUTION` at a time. (The tree before erratum 14 passes it too: after the go-ahead each
/// completion key holds a thread either way, and before it the gate's forced blocks let the
/// execution pool start workers whatever the cap. What erratum 14 changes for the cap is judged
/// by `analysis_batches_keep_their_threads_while_stalled_keys_wait_for_the_go_ahead`.) Judged:
/// the peak number of actions running at once. Its `max_threads` line goes with the thread cap
/// in stage 7 (restart plan erratum 12, G4).
#[test]
fn batch_slots_run_in_parallel_while_stalled_keys_wait_for_the_go_ahead() {
    const DRIVERS: u32 = 8;
    const ACTIONS: u32 = 6;
    const EXECUTION: usize = 3;
    let running = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let (values, peak_seen) = within(120, {
        let running = running.clone();
        let peak = peak.clone();
        move || {
            let gate = StallGate::new();
            let (executor, _) = merged_executor(2, EXECUTION);
            let started = Arc::new(AtomicUsize::new(0));
            let ev = EvaluatorBuilder::new()
                .typed_function::<Driver, _>({
                    let gate = gate.clone();
                    let executor = executor.clone();
                    move |k, env| {
                        if started.fetch_add(1, Ordering::SeqCst) + 1 == DRIVERS as usize {
                            // The other drivers have handed their keys on (they wait for them).
                            std::thread::sleep(Duration::from_millis(200));
                            give_go_ahead(&gate, &executor);
                        }
                        let Some(v) = env.get_value(Completion(k.0))? else {
                            return Ok(None);
                        };
                        Ok(Some(format!("d({v})")))
                    }
                })
                .typed_function::<Completion, _>(|k, env| {
                    let Some(lib) = env.get_value(Lib)? else {
                        return Ok(None);
                    };
                    Ok(Some(format!("c{}({lib})", k.0)))
                })
                .typed_function::<Lib, _>(|_, env| {
                    let actions: Vec<SkyKey> =
                        (0..ACTIONS).map(|i| SkyKey::new(Action(i))).collect();
                    let _ = env.get_values_and_exceptions(&actions)?;
                    if env.values_missing() {
                        return Ok(None);
                    }
                    Ok(Some("lib".to_owned()))
                })
                .typed_function::<Action, _>({
                    let running = running.clone();
                    let peak = peak.clone();
                    move |k, _| {
                        let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                        peak.fetch_max(now, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(300));
                        running.fetch_sub(1, Ordering::SeqCst);
                        Ok(Some(format!("a{}", k.0)))
                    }
                })
                .build();
            let cap = 2 * DRIVERS as usize + EXECUTION + 2;
            let ctx = context_with(executor, &gate, true, cap);
            let roots: Vec<SkyKey> = (0..DRIVERS).map(|i| SkyKey::new(Driver(i))).collect();
            let r = ev.evaluate(&roots, &ctx).unwrap();
            let values: Vec<Option<String>> = (0..DRIVERS)
                .map(|i| r.get(&Driver(i)).map(|v| (*v).clone()))
                .collect();
            (values, peak.load(Ordering::SeqCst))
        }
    });
    let expected: Vec<Option<String>> = (0..DRIVERS)
        .map(|i| Some(format!("d(c{i}(lib))")))
        .collect();
    assert_eq!(values, expected);
    assert_eq!(
        peak_seen, EXECUTION,
        "the actions ran {peak_seen} at a time, not on the execution pool's {EXECUTION} threads"
    );
}

/// A regular key that a driver asks for in a batch before the go-ahead: the analysis of other
/// targets that goes on while completion keys wait (an overlap below 100 %).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Analysis(u32);
impl Key for Analysis {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("STALL_TEST_ANALYSIS");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
}

/// What erratum 14 changes for the thread cap. `DRIVERS - 1` drivers each hand a stallable
/// completion key to the execution pool and wait for it; the last driver to start then asks for a
/// batch of `ANALYSES` regular keys, and gives the go-ahead once they are done. Under a thread cap
/// that the waiting drivers and the regular pool's `REGULAR` workers fit in, the batch runs
/// `REGULAR` at a time. Before erratum 14 each completion key waiting for the go-ahead held a
/// thread at the gate, counted against the cap, so the batch's slots got no worker and its
/// requester ran them one at a time. Judged: the peak number of analysis keys running at once.
/// Its `max_threads` line goes with the thread cap in stage 7 (restart plan erratum 12, G4).
#[test]
fn analysis_batches_keep_their_threads_while_stalled_keys_wait_for_the_go_ahead() {
    const DRIVERS: usize = 8;
    const ANALYSES: u32 = 6;
    const REGULAR: usize = 3;
    let running = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let (values, peak_seen) = within(120, {
        let running = running.clone();
        let peak = peak.clone();
        move || {
            let gate = StallGate::new();
            let (executor, _) = merged_executor(REGULAR, 2);
            let started = Arc::new(AtomicUsize::new(0));
            let ev = EvaluatorBuilder::new()
                .typed_function::<Driver, _>({
                    let gate = gate.clone();
                    let executor = executor.clone();
                    move |k, env| {
                        if started.fetch_add(1, Ordering::SeqCst) + 1 == DRIVERS {
                            // The other drivers have handed their keys on (they wait for them).
                            std::thread::sleep(Duration::from_millis(200));
                            let keys: Vec<SkyKey> =
                                (0..ANALYSES).map(|i| SkyKey::new(Analysis(i))).collect();
                            let _ = env.get_values_and_exceptions(&keys)?;
                            if env.values_missing() {
                                return Ok(None);
                            }
                            give_go_ahead(&gate, &executor);
                            return Ok(Some("analysed".to_owned()));
                        }
                        let Some(v) = env.get_value(Completion(k.0))? else {
                            return Ok(None);
                        };
                        Ok(Some(format!("d({v})")))
                    }
                })
                .typed_function::<Completion, _>(|k, _| Ok(Some(format!("c{}", k.0))))
                .typed_function::<Analysis, _>({
                    let running = running.clone();
                    let peak = peak.clone();
                    move |k, _| {
                        let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                        peak.fetch_max(now, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(300));
                        running.fetch_sub(1, Ordering::SeqCst);
                        Ok(Some(format!("a{}", k.0)))
                    }
                })
                .build();
            let cap = DRIVERS + REGULAR + 1;
            let ctx = context_with(executor, &gate, true, cap);
            let roots: Vec<SkyKey> = (0..DRIVERS as u32)
                .map(|i| SkyKey::new(Driver(i)))
                .collect();
            let r = ev.evaluate(&roots, &ctx).unwrap();
            let values: Vec<Option<String>> = (0..DRIVERS as u32)
                .map(|i| r.get(&Driver(i)).map(|v| (*v).clone()))
                .collect();
            (values, peak.load(Ordering::SeqCst))
        }
    });
    assert_eq!(
        values
            .iter()
            .filter(|v| v.as_deref() == Some("analysed"))
            .count(),
        1,
        "{values:?}"
    );
    assert!(
        values
            .iter()
            .filter(|v| v.as_deref() != Some("analysed"))
            .all(|v| v.as_deref().is_some_and(|v| v.starts_with("d(c"))),
        "{values:?}"
    );
    assert_eq!(
        peak_seen, REGULAR,
        "the analysis keys ran {peak_seen} at a time, not on the regular pool's {REGULAR} threads"
    );
}

/// Before the go-ahead the handed-off completion keys hold no thread of the execution pool (its
/// peak of live workers is 0 when the last driver gives the go-ahead); after it each is computed
/// once.
#[test]
fn a_stalled_hand_off_holds_no_thread_before_the_go_ahead() {
    const DRIVERS: u32 = 4;
    let (values, live_before, runs) = within(60, || {
        let gate = StallGate::new();
        let (executor, execution_pool) = merged_executor(2, 2);
        let started = Arc::new(AtomicUsize::new(0));
        let live_before = Arc::new(Mutex::new(None));
        let runs = Arc::new(AtomicUsize::new(0));
        let ev = EvaluatorBuilder::new()
            .typed_function::<Driver, _>({
                let gate = gate.clone();
                let executor = executor.clone();
                let live_before = live_before.clone();
                move |k, env| {
                    if started.fetch_add(1, Ordering::SeqCst) + 1 == DRIVERS as usize {
                        // The other drivers have handed their keys on (they wait for them).
                        std::thread::sleep(Duration::from_millis(200));
                        *live_before.lock() = Some(execution_pool.measurements().peak_live);
                        give_go_ahead(&gate, &executor);
                    }
                    let Some(v) = env.get_value(Completion(k.0))? else {
                        return Ok(None);
                    };
                    Ok(Some(format!("d({v})")))
                }
            })
            .typed_function::<Completion, _>({
                let runs = runs.clone();
                move |k, _| {
                    runs.fetch_add(1, Ordering::SeqCst);
                    Ok(Some(format!("c{}", k.0)))
                }
            })
            .build();
        let ctx = context_with(executor, &gate, true, 512);
        let roots: Vec<SkyKey> = (0..DRIVERS).map(|i| SkyKey::new(Driver(i))).collect();
        let r = ev.evaluate(&roots, &ctx).unwrap();
        let values: Vec<Option<String>> = (0..DRIVERS)
            .map(|i| r.get(&Driver(i)).map(|v| (*v).clone()))
            .collect();
        let live_before = *live_before.lock();
        (values, live_before, runs.load(Ordering::SeqCst))
    });
    let expected: Vec<Option<String>> = (0..DRIVERS).map(|i| Some(format!("d(c{i})"))).collect();
    assert_eq!(values, expected);
    assert_eq!(
        live_before,
        Some(0),
        "a waiting completion key held a thread"
    );
    assert_eq!(runs, DRIVERS as usize);
}

/// The go-ahead's giver ends at once after it: the tasks it launched have not started yet, but
/// the evaluation is not quiescent (the gate is open), so none is dropped and every driver gets
/// its completion key's value.
#[test]
fn a_stalled_task_launched_by_the_go_ahead_runs() {
    const DRIVERS: u32 = 4;
    let values = within(60, || {
        let gate = StallGate::new();
        let (executor, _) = merged_executor(2, 1);
        let started = Arc::new(AtomicUsize::new(0));
        let ev = EvaluatorBuilder::new()
            .typed_function::<Driver, _>({
                let gate = gate.clone();
                let executor = executor.clone();
                move |k, env| {
                    if started.fetch_add(1, Ordering::SeqCst) + 1 == DRIVERS as usize {
                        std::thread::sleep(Duration::from_millis(100));
                        give_go_ahead(&gate, &executor);
                        return Ok(Some("gave the go-ahead".to_owned()));
                    }
                    let Some(v) = env.get_value(Completion(k.0))? else {
                        return Ok(None);
                    };
                    Ok(Some(format!("d({v})")))
                }
            })
            .typed_function::<Completion, _>(|k, _| {
                std::thread::sleep(Duration::from_millis(50));
                Ok(Some(format!("c{}", k.0)))
            })
            .build();
        let ctx = context_with(executor, &gate, true, 512);
        let roots: Vec<SkyKey> = (0..DRIVERS).map(|i| SkyKey::new(Driver(i))).collect();
        let r = ev.evaluate(&roots, &ctx).unwrap();
        (0..DRIVERS)
            .map(|i| r.get(&Driver(i)).map(|v| (*v).clone()))
            .filter(|v| v.as_deref() != Some("gave the go-ahead"))
            .collect::<Vec<_>>()
    });
    assert_eq!(values.len(), DRIVERS as usize - 1);
    assert!(
        values
            .iter()
            .all(|v| v.as_deref().is_some_and(|v| v.starts_with("d(c"))),
        "{values:?}"
    );
}

/// No go-ahead comes: `Driver(0)` hands `Completion(0)` on, and `Driver(1)` asks for the batch
/// [`Completion(10)`, `Completion(11)`], whose slots wait in the stall queue with no thread parked
/// at the gate (erratum 13, K-2). At the quiescence the gate is released and the stalled tasks are
/// dropped: the completion keys never run, the drivers end not done, and the evaluation ends.
/// (Without keep_going and with a done root `Input("id")`, as `released_stallable_key_evaluation`.)
#[test]
fn stalled_tasks_are_dropped_at_quiescence_without_the_go_ahead() {
    let (drivers, runs, gate_state, releases) = within(60, || {
        let gate = StallGate::new();
        let (executor, _) = merged_executor(2, 2);
        let runs = Arc::new(AtomicUsize::new(0));
        let ev = EvaluatorBuilder::new()
            .typed_function::<Driver, _>(|k, env| {
                if k.0 == 1 {
                    let keys = [SkyKey::new(Completion(10)), SkyKey::new(Completion(11))];
                    let _ = env.get_values_and_exceptions(&keys)?;
                    if env.values_missing() {
                        return Ok(None);
                    }
                    return Ok(Some("batch".to_owned()));
                }
                let Some(v) = env.get_value(Completion(k.0))? else {
                    return Ok(None);
                };
                Ok(Some(format!("d({v})")))
            })
            .typed_function::<Completion, _>({
                let runs = runs.clone();
                move |k, _| {
                    runs.fetch_add(1, Ordering::SeqCst);
                    Ok(Some(format!("c{}", k.0)))
                }
            })
            .inject(Input("id"), "u".to_owned())
            .build();
        let ctx = context_with(executor, &gate, false, 512);
        let r = ev
            .evaluate(
                &[
                    SkyKey::new(Input("id")),
                    SkyKey::new(Driver(0)),
                    SkyKey::new(Driver(1)),
                ],
                &ctx,
            )
            .unwrap();
        let drivers = (r.get(&Driver(0)).is_some(), r.get(&Driver(1)).is_some());
        let releases = ev.releases_for_testing.lock().clone();
        (drivers, runs.load(Ordering::SeqCst), gate.state(), releases)
    });
    assert_eq!(drivers, (false, false));
    assert_eq!(runs, 0);
    assert_eq!(gate_state, StallGateState::Released);
    assert_eq!(releases, ["gate"]);
}

/// Without keep_going, an error while completion keys wait in the stall queue stops the
/// evaluation; its quiescence drops them (the abort does not keep them from it), so the
/// evaluation returns with the error and the keys never run.
#[test]
fn stalled_tasks_are_dropped_when_the_evaluation_aborts() {
    const DRIVERS: u32 = 3;
    let (has_error, failed, runs) = within(60, || {
        let gate = StallGate::new();
        let (executor, _) = merged_executor(2, 2);
        let started = Arc::new(AtomicUsize::new(0));
        let runs = Arc::new(AtomicUsize::new(0));
        let ev = EvaluatorBuilder::new()
            .typed_function::<Driver, _>(move |k, env| {
                if started.fetch_add(1, Ordering::SeqCst) + 1 == DRIVERS as usize {
                    std::thread::sleep(Duration::from_millis(100));
                    return Err(
                        SkyFunctionException::persistent(SomeErrorException("bad".into())).into(),
                    );
                }
                let Some(v) = env.get_value(Completion(k.0))? else {
                    return Ok(None);
                };
                Ok(Some(format!("d({v})")))
            })
            .typed_function::<Completion, _>({
                let runs = runs.clone();
                move |k, _| {
                    runs.fetch_add(1, Ordering::SeqCst);
                    Ok(Some(format!("c{}", k.0)))
                }
            })
            .build();
        let ctx = context_with(executor, &gate, false, 512);
        let roots: Vec<SkyKey> = (0..DRIVERS).map(|i| SkyKey::new(Driver(i))).collect();
        let r = ev.evaluate(&roots, &ctx).unwrap();
        let failed = (0..DRIVERS)
            .filter(|&i| r.get_error(&SkyKey::new(Driver(i))).is_some())
            .count();
        (r.has_error(), failed, runs.load(Ordering::SeqCst))
    });
    assert!(has_error);
    assert_eq!(failed, 1);
    assert_eq!(runs, 0);
}

/// A stallable root (Java enqueues each root, ParallelEvaluator.java:141-147, a stallable one with
/// the stall flag, NodeEntryVisitor.java:256-259) waits in the stall queue for the go-ahead, which
/// the regular root `Driver(0)` gives; it then runs.
#[test]
fn a_stallable_root_waits_for_the_go_ahead_in_the_stall_queue() {
    let (completion, driver) = within(60, || {
        let gate = StallGate::new();
        let (executor, _) = merged_executor(2, 1);
        let ev = EvaluatorBuilder::new()
            .typed_function::<Driver, _>({
                let gate = gate.clone();
                let executor = executor.clone();
                move |_, _| {
                    std::thread::sleep(Duration::from_millis(100));
                    give_go_ahead(&gate, &executor);
                    Ok(Some("gave the go-ahead".to_owned()))
                }
            })
            .typed_function::<Completion, _>({
                let gate = gate.clone();
                move |k, _| Ok(Some(format!("c{} at {:?}", k.0, gate.state())))
            })
            .build();
        let ctx = context_with(executor, &gate, true, 512);
        let r = ev
            .evaluate(&[SkyKey::new(Completion(0)), SkyKey::new(Driver(0))], &ctx)
            .unwrap();
        (
            r.get(&Completion(0)).map(|v| (*v).clone()),
            r.get(&Driver(0)).map(|v| (*v).clone()),
        )
    });
    assert_eq!(completion.as_deref(), Some("c0 at Open"));
    assert_eq!(driver.as_deref(), Some("gave the go-ahead"));
}

/// No go-ahead comes: the stallable root's task is dropped at the quiescence, the root not
/// evaluated, as Java's runnable that is never launched leaves it.
#[test]
fn a_stallable_root_without_the_go_ahead_is_not_evaluated() {
    let (completion, runs, releases) = within(60, || {
        let gate = StallGate::new();
        let (executor, _) = merged_executor(2, 1);
        let runs = Arc::new(AtomicUsize::new(0));
        let ev = EvaluatorBuilder::new()
            .typed_function::<Completion, _>({
                let runs = runs.clone();
                move |k, _| {
                    runs.fetch_add(1, Ordering::SeqCst);
                    Ok(Some(format!("c{}", k.0)))
                }
            })
            .inject(Input("id"), "u".to_owned())
            .build();
        let ctx = context_with(executor, &gate, false, 512);
        let r = ev
            .evaluate(
                &[SkyKey::new(Input("id")), SkyKey::new(Completion(0))],
                &ctx,
            )
            .unwrap();
        let releases = ev.releases_for_testing.lock().clone();
        (
            r.get(&Completion(0)).is_some(),
            runs.load(Ordering::SeqCst),
            releases,
        )
    });
    assert!(!completion);
    assert_eq!(runs, 0);
    assert_eq!(releases, ["gate"]);
}

/// A restartable stallable key's node task (`Run::submit_node_task`) waits in the stall queue for
/// the go-ahead, which the blocking root `Driver(0)` gives; the restartable `RDriver(0)` that
/// asked for it then runs again and gets its value.
#[test]
fn a_restartable_stallable_key_waits_for_the_go_ahead() {
    let (rdriver, seen) = within(60, || {
        let gate = StallGate::new();
        let (executor, _) = merged_executor(2, 1);
        let ev = EvaluatorBuilder::new()
            .typed_function::<RDriver, _>(|k, env| {
                let Some(v) = env.get_value(RCompletion(k.0))? else {
                    return Ok(None);
                };
                Ok(Some(format!("r({v})")))
            })
            .typed_function::<RCompletion, _>({
                let gate = gate.clone();
                move |k, _| Ok(Some(format!("rc{} at {:?}", k.0, gate.state())))
            })
            .typed_function::<Driver, _>({
                let gate = gate.clone();
                let executor = executor.clone();
                move |_, _| {
                    std::thread::sleep(Duration::from_millis(100));
                    give_go_ahead(&gate, &executor);
                    Ok(Some("gave the go-ahead".to_owned()))
                }
            })
            .restartable(RDriver::FUNCTION)
            .restartable(RCompletion::FUNCTION)
            .build();
        let ctx = context_with(executor, &gate, true, 512);
        let r = ev
            .evaluate(&[SkyKey::new(RDriver(0)), SkyKey::new(Driver(0))], &ctx)
            .unwrap();
        (
            r.get(&RDriver(0)).map(|v| (*v).clone()),
            r.get(&Driver(0)).map(|v| (*v).clone()),
        )
    });
    assert_eq!(rdriver.as_deref(), Some("r(rc0 at Open)"));
    assert_eq!(seen.as_deref(), Some("gave the go-ahead"));
}

/// No go-ahead comes: the restartable stallable key's node task is dropped at the quiescence and
/// never runs; the key and the restartable `RDriver(0)` that asked for it stay not done, as Java's
/// never-launched runnable leaves them. A stallable blocking root (`Completion(5)`, a root of the
/// evaluation with a restartable root, one task each) is dropped the same way.
#[test]
fn a_restartable_stallable_key_without_the_go_ahead_stays_in_flight() {
    let (rdriver, rcompletion, runs, releases) = within(60, || {
        let gate = StallGate::new();
        let (executor, _) = merged_executor(2, 1);
        let runs = Arc::new(AtomicUsize::new(0));
        let ev = EvaluatorBuilder::new()
            .typed_function::<RDriver, _>(|k, env| {
                let Some(v) = env.get_value(RCompletion(k.0))? else {
                    return Ok(None);
                };
                Ok(Some(format!("r({v})")))
            })
            .typed_function::<RCompletion, _>({
                let runs = runs.clone();
                move |k, _| {
                    runs.fetch_add(1, Ordering::SeqCst);
                    Ok(Some(format!("rc{}", k.0)))
                }
            })
            .typed_function::<Completion, _>({
                let runs = runs.clone();
                move |k, _| {
                    runs.fetch_add(1, Ordering::SeqCst);
                    Ok(Some(format!("c{}", k.0)))
                }
            })
            .inject(Input("id"), "u".to_owned())
            .restartable(RDriver::FUNCTION)
            .restartable(RCompletion::FUNCTION)
            .build();
        let ctx = context_with(executor, &gate, false, 512);
        let r = ev
            .evaluate(
                &[
                    SkyKey::new(Input("id")),
                    SkyKey::new(RDriver(0)),
                    SkyKey::new(Completion(5)),
                ],
                &ctx,
            )
            .unwrap();
        let releases = ev.releases_for_testing.lock().clone();
        (
            r.get(&RDriver(0)).is_some(),
            r.get(&RCompletion(0)).is_some(),
            runs.load(Ordering::SeqCst),
            releases,
        )
    });
    assert!(!rdriver);
    assert!(!rcompletion);
    assert_eq!(runs, 0);
    assert_eq!(releases, ["gate"]);
}

// Review of 58a, P14-1 to P14-4: the account follows what the executor did with a task handed on
// with the stall flag, a thread that waits for a held task frees a root task, and a launched task
// runs as the execution pool's.

/// Review of 58a, P14-1. Six drivers, two root tasks (parallelism 2). Each driver analyses (a
/// sleep), then hands its completion key to the execution pool, where it is held until the
/// go-ahead, and waits for it; the last driver to start gives the go-ahead. A driver that waits
/// for a held task frees a root task, as a driver parked at the gate did before erratum 14, so the
/// drivers past the first two are analysed two at a time; if a root task were asked for only when
/// no thread runs, they would be analysed one at a time. Judged: the peak number of those drivers
/// analysing at once.
#[test]
fn roots_past_the_parallelism_are_analysed_beside_threads_that_wait_for_held_tasks() {
    const DRIVERS: usize = 6;
    let (values, late_peak, wall) = within(120, || {
        let gate = StallGate::new();
        let (executor, _) = merged_executor(2, 2);
        let started = Arc::new(AtomicUsize::new(0));
        let late_running = Arc::new(AtomicUsize::new(0));
        let late_peak = Arc::new(AtomicUsize::new(0));
        let ev = EvaluatorBuilder::new()
            .typed_function::<Driver, _>({
                let gate = gate.clone();
                let executor = executor.clone();
                let late_peak = late_peak.clone();
                move |k, env| {
                    let order = started.fetch_add(1, Ordering::SeqCst);
                    if order >= 2 {
                        let now = late_running.fetch_add(1, Ordering::SeqCst) + 1;
                        late_peak.fetch_max(now, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(400));
                        late_running.fetch_sub(1, Ordering::SeqCst);
                    } else {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    if order + 1 == DRIVERS {
                        give_go_ahead(&gate, &executor);
                    }
                    let Some(v) = env.get_value(Completion(k.0))? else {
                        return Ok(None);
                    };
                    Ok(Some(format!("d({v})")))
                }
            })
            .typed_function::<Completion, _>(|k, _| Ok(Some(format!("c{}", k.0))))
            .build();
        let ctx = context_with(executor, &gate, true, 512);
        let roots: Vec<SkyKey> = (0..DRIVERS as u32)
            .map(|i| SkyKey::new(Driver(i)))
            .collect();
        let start = std::time::Instant::now();
        let r = ev.evaluate(&roots, &ctx).unwrap();
        let wall = start.elapsed();
        let values: Vec<Option<String>> = (0..DRIVERS as u32)
            .map(|i| r.get(&Driver(i)).map(|v| (*v).clone()))
            .collect();
        (values, late_peak.load(Ordering::SeqCst), wall)
    });
    eprintln!("P14-1: {DRIVERS} drivers, late analyses at once {late_peak}, wall time {wall:?}");
    let expected: Vec<Option<String>> = (0..DRIVERS).map(|i| Some(format!("d(c{i})"))).collect();
    assert_eq!(values, expected);
    assert_eq!(
        late_peak, 2,
        "the drivers past the first two were analysed {late_peak} at a time, not two"
    );
}

/// Review of 58a, P14-2. An executor with an execution pool holds a stallable key's task until
/// the go-ahead; an evaluation without a stall gate breaks the engine's invariant. It is the
/// evaluation's crash, and the evaluation ends (the held task is dropped at its quiescence),
/// where the account would otherwise wait for the held task for ever.
#[test]
fn a_task_held_until_the_go_ahead_without_a_stall_gate_crashes_the_evaluation() {
    let (message, runs) = within(60, || {
        let (executor, _) = merged_executor(2, 1);
        let runs = Arc::new(AtomicUsize::new(0));
        let ev = EvaluatorBuilder::new()
            .typed_function::<Driver, _>(|k, env| {
                let Some(v) = env.get_value(Completion(k.0))? else {
                    return Ok(None);
                };
                Ok(Some(format!("d({v})")))
            })
            .typed_function::<Completion, _>({
                let runs = runs.clone();
                move |k, _| {
                    runs.fetch_add(1, Ordering::SeqCst);
                    Ok(Some(format!("c{}", k.0)))
                }
            })
            .build();
        let ctx = EvaluationContext {
            keep_going: true,
            parallelism: 2,
            max_threads: 512,
            executor: Some(executor),
            ..EvaluationContext::default()
        };
        let crash = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            ev.evaluate(&[SkyKey::new(Driver(0))], &ctx)
        }))
        .expect_err("the evaluation must rethrow the broken invariant's crash");
        let message = crash
            .downcast_ref::<String>()
            .cloned()
            .unwrap_or_else(|| "<not a string>".to_owned());
        (message, runs.load(Ordering::SeqCst))
    });
    assert!(
        message.contains(
            "the executor held a task until the go-ahead in an evaluation without a stall gate"
        ),
        "{message}"
    );
    assert_eq!(runs, 0);
}

/// Review of 58a, P14-4. A stallable key that is not an execution-phase key, as a root: its task
/// is held until the go-ahead and then launched on the execution pool
/// (MultiExecutorQueueVisitor.java:150-158), so it runs as one of that pool's: the
/// execution-phase key it asks for is computed on its own thread, as any execution-phase key's
/// dep is there, not handed to the execution pool as from a regular pool's thread.
#[test]
fn a_launched_task_runs_as_the_execution_pools_whatever_its_route() {
    let (stalled, action_thread_is_its_requesters) = within(60, || {
        let gate = StallGate::new();
        let (executor, _) = merged_executor(2, 2);
        let requester = Arc::new(Mutex::new(None));
        let same = Arc::new(Mutex::new(None));
        let ev = EvaluatorBuilder::new()
            .typed_function::<Driver, _>({
                let gate = gate.clone();
                let executor = executor.clone();
                move |_, _| {
                    std::thread::sleep(Duration::from_millis(100));
                    give_go_ahead(&gate, &executor);
                    Ok(Some("gave the go-ahead".to_owned()))
                }
            })
            .typed_function::<Stalled, _>({
                let requester = requester.clone();
                move |k, env| {
                    *requester.lock() = Some(std::thread::current().id());
                    let Some(v) = env.get_value(Action(k.0))? else {
                        return Ok(None);
                    };
                    Ok(Some(format!("s({v})")))
                }
            })
            .typed_function::<Action, _>({
                let requester = requester.clone();
                let same = same.clone();
                move |k, _| {
                    *same.lock() = Some(*requester.lock() == Some(std::thread::current().id()));
                    Ok(Some(format!("a{}", k.0)))
                }
            })
            .build();
        let ctx = context_with(executor, &gate, true, 512);
        let r = ev
            .evaluate(&[SkyKey::new(Stalled(0)), SkyKey::new(Driver(0))], &ctx)
            .unwrap();
        let same = *same.lock();
        (r.get(&Stalled(0)).map(|v| (*v).clone()), same)
    });
    assert_eq!(stalled.as_deref(), Some("s(a0)"));
    assert_eq!(
        action_thread_is_its_requesters,
        Some(true),
        "the launched task handed its execution-phase dep to the execution pool"
    );
}

/// Records the keys the progress receiver is told are evaluated (`evaluated`) or deleted.
#[derive(Default)]
struct RootReports {
    evaluated: Mutex<Vec<SkyKey>>,
    deleted: Mutex<Vec<SkyKey>>,
}
impl EvaluationProgressReceiver for RootReports {
    fn deleted(&self, sky_key: &SkyKey) {
        self.deleted.lock().push(sky_key.clone());
    }
    fn evaluated(
        &self,
        sky_key: &SkyKey,
        _state: EvaluationState,
        _new_value: Option<&SkyValue>,
        _new_error: Option<&ErrorInfo>,
        _direct_deps: Option<&GroupedDeps>,
    ) {
        self.evaluated.lock().push(sky_key.clone());
    }
}

/// A stallable root that was done before the evaluation is reported to the progress receiver at
/// once, without the go-ahead and without a task, while another root is evaluated (Java,
/// ParallelEvaluator.java:150-156: DONE, `informProgressReceiverThatValueIsDone` on the
/// evaluating thread). Review of 58b, A-15: it was handed to a held task, which the quiescence
/// without the go-ahead dropped, so the report was never made.
#[test]
fn a_stallable_root_done_before_the_evaluation_is_reported_at_once_without_the_go_ahead() {
    let reported = within(60, || {
        let reports = Arc::new(RootReports::default());
        let ev = EvaluatorBuilder::new()
            .progress_receiver(reports.clone())
            .typed_function::<Completion, _>(move |k, _| Ok(Some(format!("c{}", k.0))))
            .typed_function::<Driver, _>(move |k, _| Ok(Some(format!("d{}", k.0))))
            .build();
        // First evaluation, without a stall gate: the completion key is evaluated and done.
        let r = ev
            .evaluate(&[SkyKey::new(Completion(0))], &ctx(false, 2))
            .unwrap();
        assert!(r.get(&Completion(0)).is_some(), "{r:?}");
        reports.evaluated.lock().clear();
        // Second evaluation: no go-ahead; a regular root that is not done keeps it going.
        let gate = StallGate::new();
        let (executor, _) = merged_executor(2, 1);
        let ctx = context_with(executor, &gate, false, 512);
        let r = ev
            .evaluate(&[SkyKey::new(Completion(0)), SkyKey::new(Driver(0))], &ctx)
            .unwrap();
        assert!(r.get(&Driver(0)).is_some(), "{r:?}");
        let evaluated = reports.evaluated.lock().clone();
        evaluated.contains(&SkyKey::new(Completion(0)))
    });
    assert!(
        reported,
        "the stallable root done before the evaluation was not reported"
    );
}

/// A stallable root whose task is dropped at the quiescence without the go-ahead is in flight,
/// with its null reverse dep, as Java's root is after `addReverseDepAndCheckIfDone(null)` and
/// `enqueueEvaluation` (ParallelEvaluator.java:145-149): the next evaluation deletes it
/// (AbstractInMemoryMemoizingEvaluator.java:131-134). Review of 58b, A-15: it was only created,
/// not in flight, and the next evaluation kept it.
#[test]
fn a_dropped_stallable_root_is_in_flight_and_is_deleted_at_the_next_evaluation() {
    let (first_value, deleted) = within(60, || {
        let reports = Arc::new(RootReports::default());
        let ev = EvaluatorBuilder::new()
            .progress_receiver(reports.clone())
            .typed_function::<Completion, _>(move |k, _| Ok(Some(format!("c{}", k.0))))
            .inject(Input("id"), "u".to_owned())
            .build();
        let gate = StallGate::new();
        let (executor, _) = merged_executor(2, 1);
        let ctx = context_with(executor, &gate, false, 512);
        let r = ev
            .evaluate(
                &[SkyKey::new(Input("id")), SkyKey::new(Completion(0))],
                &ctx,
            )
            .unwrap();
        let first_value = r.get(&Completion(0)).is_some();
        let gate = StallGate::new();
        let (executor, _) = merged_executor(2, 1);
        let ctx = context_with(executor, &gate, false, 512);
        ev.evaluate(&[SkyKey::new(Input("id"))], &ctx).unwrap();
        let deleted = reports.deleted.lock().clone();
        (first_value, deleted.contains(&SkyKey::new(Completion(0))))
    });
    assert!(
        !first_value,
        "the stallable root was evaluated without the go-ahead"
    );
    assert!(
        deleted,
        "the dropped stallable root was not deleted at the next evaluation"
    );
}

/// Guard (it passes before and after the A-15 step): a stallable root that a dep request of an
/// earlier root already registered answers ALREADY_EVALUATING on the evaluating thread and gets
/// no task of its own (ParallelEvaluator.java:157-158); it is evaluated once, by the request,
/// after the go-ahead.
#[test]
fn a_stallable_root_already_evaluating_as_a_dep_of_an_earlier_root_is_evaluated_once() {
    use crate::graph_listener::{Context as ListenerContext, EventType, Order};
    let (completion, driver, runs) = within(60, || {
        let gate = StallGate::new();
        let (executor, _) = merged_executor(2, 1);
        let runs = Arc::new(AtomicUsize::new(0));
        let ev = EvaluatorBuilder::new()
            .typed_function::<Driver, _>({
                let gate = gate.clone();
                let executor = executor.clone();
                move |k, env| {
                    if k.0 == 1 {
                        std::thread::sleep(Duration::from_millis(200));
                        give_go_ahead(&gate, &executor);
                        return Ok(Some("gave the go-ahead".to_owned()));
                    }
                    let Some(v) = env.get_value(Completion(0))? else {
                        return Ok(None);
                    };
                    Ok(Some(format!("d({v})")))
                }
            })
            .typed_function::<Completion, _>({
                let runs = runs.clone();
                move |k, _| {
                    runs.fetch_add(1, Ordering::SeqCst);
                    Ok(Some(format!("c{}", k.0)))
                }
            })
            .build();
        // The evaluating thread's registration of the stallable root waits until the request of
        // `Driver(0)` has registered it.
        let driver_registered = Arc::new(AtomicBool::new(false));
        {
            let driver_registered = driver_registered.clone();
            ev.graph.listeners_for_testing.inject(Arc::new(
                move |key: &SkyKey,
                      event_type: EventType,
                      order: Order,
                      context: &ListenerContext| {
                    if *key != SkyKey::new(Completion(0)) || event_type != EventType::AddReverseDep
                    {
                        return;
                    }
                    match (order, context) {
                        (Order::After, ListenerContext::Key(parent))
                            if *parent == SkyKey::new(Driver(0)) =>
                        {
                            driver_registered.store(true, Ordering::SeqCst);
                        }
                        (Order::Before, ListenerContext::Null) => {
                            for _ in 0..3000 {
                                if driver_registered.load(Ordering::SeqCst) {
                                    return;
                                }
                                std::thread::sleep(Duration::from_millis(10));
                            }
                            panic!("Driver(0) did not request Completion(0) within 30 s");
                        }
                        _ => {}
                    }
                },
            ));
        }
        let ctx = context_with(executor, &gate, true, 512);
        let r = ev
            .evaluate(
                &[
                    SkyKey::new(Driver(0)),
                    SkyKey::new(Completion(0)),
                    SkyKey::new(Driver(1)),
                ],
                &ctx,
            )
            .unwrap();
        (
            r.get(&Completion(0)).map(|v| (*v).clone()),
            r.get(&Driver(0)).map(|v| (*v).clone()),
            runs.load(Ordering::SeqCst),
        )
    });
    assert_eq!(completion.as_deref(), Some("c0"));
    assert_eq!(driver.as_deref(), Some("d(c0)"));
    assert_eq!(runs, 1);
}
