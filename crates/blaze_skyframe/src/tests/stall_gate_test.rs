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
