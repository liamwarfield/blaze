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
    assert_eq!(gate.state(), StallGateState::Closed);
}
