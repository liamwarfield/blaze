//! Port of `com.google.devtools.build.skyframe.state`: state machines that a `SkyFunction` (or a
//! utility outside Skyframe) drives over Skyframe lookups.
//!
//! A [`StateMachine`] performs a computation in steps. A step may request Skyframe values
//! ([`Tasks::look_up`]) and start logically concurrent sub-machines ([`Tasks::enqueue`]); its next
//! step runs once every lookup has delivered its result and every sub-machine is done. The
//! [`Driver`] runs the machines in *rounds*: it runs every ready task (a global FIFO queue, so
//! sub-tasks of different parents interleave in the order they were enqueued), then requests the
//! keys of all the lookups those tasks added as one grouped request, in the order they were added,
//! and delivers the results to their sinks in that order; the tasks whose last pending child
//! finished are ready for the next round.
//!
//! PORT: Java's driver exists to survive Skyframe restarts: a lookup whose value is not done yet is
//! kept pending, the function returns null, and the driver resumes after the restart. Blaze's
//! evaluator blocks: a request returns once its values are computed, so a lookup is pending only
//! when its value is missing because of an error (an unhandled exception, a cycle, an aborted
//! evaluation). The rounds and their order are those Java has when every looked-up value is done.
//!
//! PORT: Java's machines are objects whose `step` returns the next state (often a method
//! reference of the same object), and whose sinks are methods of the producer. Here a state is a
//! boxed closure ([`state`]) and a sink a boxed closure; a producer shares its fields with them
//! through `Rc<RefCell<..>>` or borrowed `RefCell`s (the driver runs on one thread; a driver's
//! machines may borrow for the driver's lifetime `'a`).

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fmt;
use std::rc::Rc;

use blaze_util::check_state;

use std::sync::Arc;

use crate::environment::{QueryDepCallback, downcast_value};
use crate::{Environment, Interrupted, Key, SkyError, SkyKey, SkyValue, SkyframeLookupResult};

/// What a step returns: the next state, or `None` when the machine is done (Java
/// `StateMachine.DONE`).
pub type Next<'a> = Option<Box<dyn StateMachine<'a> + 'a>>;

/// A computation in steps.
// Java: com/google/devtools/build/skyframe/state/StateMachine.java:55 StateMachine
pub trait StateMachine<'a> {
    /// Performs the next computation step: requests values and enqueues sub-machines through
    /// `tasks`, and returns the next state (`None` when done).
    // Java: com/google/devtools/build/skyframe/state/StateMachine.java:80 StateMachine.step
    fn step(self: Box<Self>, tasks: &mut Tasks<'_, 'a>) -> Result<Next<'a>, Interrupted>;
}

impl<'a, F> StateMachine<'a> for F
where
    F: FnOnce(&mut Tasks<'_, 'a>) -> Result<Next<'a>, Interrupted>,
{
    fn step(self: Box<Self>, tasks: &mut Tasks<'_, 'a>) -> Result<Next<'a>, Interrupted> {
        (*self)(tasks)
    }
}

/// A state from a closure.
pub fn state<'a>(
    f: impl FnOnce(&mut Tasks<'_, 'a>) -> Result<Next<'a>, Interrupted> + 'a,
) -> Box<dyn StateMachine<'a> + 'a> {
    Box::new(f)
}

/// `return DONE`.
pub fn done<'a>() -> Result<Next<'a>, Interrupted> {
    Ok(None)
}

/// `return nextState`.
pub fn next<'a>(
    f: impl FnOnce(&mut Tasks<'_, 'a>) -> Result<Next<'a>, Interrupted> + 'a,
) -> Result<Next<'a>, Interrupted> {
    Ok(Some(state(f)))
}

/// The result a lookup's handler is offered.
pub enum LookupOutcome<'a> {
    Value(SkyValue),
    Exception(&'a SkyError),
}

/// A lookup's sink: takes the value (and returns true), or an exception (and returns whether it
/// handled it, Java `tryHandleExceptionInternal`).
// Java: com/google/devtools/build/skyframe/state/Lookup.java:57 Lookup.acceptValueInternal
// Java: com/google/devtools/build/skyframe/state/Lookup.java:69 Lookup.tryHandleExceptionInternal
type Handler<'a> = Box<dyn FnMut(LookupOutcome<'_>) -> bool + 'a>;

/// A pending lookup of a task.
// Java: com/google/devtools/build/skyframe/state/Lookup.java:26 Lookup
struct Lookup<'a> {
    parent: usize,
    // Java: com/google/devtools/build/skyframe/state/Lookup.java:35 Lookup.key
    key: SkyKey,
    handler: Handler<'a>,
}

/// One node of the task tree: a state machine, its parent and its pending children.
// Java: com/google/devtools/build/skyframe/state/TaskTreeNode.java:34 TaskTreeNode
struct TaskTreeNode<'a> {
    /// `None` for the root state machine.
    parent: Option<usize>,
    /// `None` once the machine is done (Java `DONE`).
    state: Option<Box<dyn StateMachine<'a> + 'a>>,
    pending_child_count: usize,
}

/// The driver's queues.
#[derive(Default)]
struct DriverState<'a> {
    nodes: Vec<TaskTreeNode<'a>>,
    ready: VecDeque<usize>,
    newly_added: Vec<Lookup<'a>>,
    pending: Vec<Lookup<'a>>,
}

impl<'a> DriverState<'a> {
    // Java: com/google/devtools/build/skyframe/state/Driver.java:115 Driver.addReady
    fn add_ready(&mut self, task: usize) {
        self.ready.push_back(task);
    }

    // Java: com/google/devtools/build/skyframe/state/Driver.java:125 Driver.addLookup
    fn add_lookup(&mut self, lookup: Lookup<'a>) {
        self.newly_added.push(lookup);
    }

    // Java: com/google/devtools/build/skyframe/state/TaskTreeNode.java:109 TaskTreeNode.signalChildDoneAndEnqueueIfReady
    fn signal_child_done_and_enqueue_if_ready(&mut self, node: usize) {
        let n = &mut self.nodes[node];
        n.pending_child_count -= 1;
        if n.pending_child_count == 0 {
            self.add_ready(node);
        }
    }

    // Java: com/google/devtools/build/skyframe/state/TaskTreeNode.java:91 TaskTreeNode.run
    fn run(&mut self, node: usize) -> Result<(), Interrupted> {
        check_state!(
            self.nodes[node].pending_child_count == 0,
            "a task runs with no pending children"
        );
        while let Some(state) = self.nodes[node].state.take() {
            let next = state.step(&mut Tasks { driver: self, node })?;
            self.nodes[node].state = next;
            if self.nodes[node].pending_child_count > 0 {
                return Ok(());
            }
        }
        if let Some(parent) = self.nodes[node].parent {
            self.signal_child_done_and_enqueue_if_ready(parent);
        }
        Ok(())
    }
}

/// The handle through which a step registers subtasks (Java `StateMachine.Tasks`, implemented by
/// `TaskTreeNode`). The step's next state runs once all of them are complete.
// Java: com/google/devtools/build/skyframe/state/StateMachine.java:87 StateMachine.Tasks
pub struct Tasks<'d, 'a> {
    driver: &'d mut DriverState<'a>,
    node: usize,
}

impl<'a> Tasks<'_, 'a> {
    /// Enqueues a subtask for logically concurrent evaluation.
    // Java: com/google/devtools/build/skyframe/state/TaskTreeNode.java:48 TaskTreeNode.enqueue
    pub fn enqueue(&mut self, subtask: Box<dyn StateMachine<'a> + 'a>) {
        self.driver.nodes[self.node].pending_child_count += 1;
        let child = self.driver.nodes.len();
        self.driver.nodes.push(TaskTreeNode {
            parent: Some(self.node),
            state: Some(subtask),
            pending_child_count: 0,
        });
        self.driver.add_ready(child);
    }

    fn add_lookup(&mut self, key: SkyKey, handler: Handler<'a>) {
        self.driver.nodes[self.node].pending_child_count += 1;
        self.driver.add_lookup(Lookup {
            parent: self.node,
            key,
            handler,
        });
    }

    /// A lookup that handles no exceptions (Java `lookUp(key, Consumer<SkyValue>)`): an
    /// exception leaves it pending, which fails the machine.
    // Java: com/google/devtools/build/skyframe/state/TaskTreeNode.java:54 TaskTreeNode.lookUp
    // Java: com/google/devtools/build/skyframe/state/Lookup.java:71 Lookup.ConsumerLookup
    pub fn look_up(&mut self, key: SkyKey, sink: impl FnOnce(SkyValue) + 'a) {
        let mut sink = Some(sink);
        self.add_lookup(
            key,
            Box::new(move |outcome| match outcome {
                // Java: com/google/devtools/build/skyframe/state/Lookup.java:90 Lookup.ConsumerLookup.acceptValueInternal
                LookupOutcome::Value(v) => {
                    (sink.take().expect("one result per lookup"))(v);
                    true
                }
                // Java: com/google/devtools/build/skyframe/state/Lookup.java:95 Lookup.ConsumerLookup.tryHandleExceptionInternal
                LookupOutcome::Exception(_) => false,
            }),
        );
    }

    /// A lookup that handles the exceptions `catch` accepts (Java `lookUp(key, exceptionClass...,
    /// sink)` with one, two or three exception classes: `catch` is the `isInstance` checks and
    /// casts, `T` the union of the classes).
    // Java: com/google/devtools/build/skyframe/state/TaskTreeNode.java:60 TaskTreeNode.lookUp
    // Java: com/google/devtools/build/skyframe/state/TaskTreeNode.java:67 TaskTreeNode.lookUp
    // Java: com/google/devtools/build/skyframe/state/TaskTreeNode.java:78 TaskTreeNode.lookUp
    // Java: com/google/devtools/build/skyframe/state/Lookup.java:100 Lookup.ValueOrExceptionLookup
    // Java: com/google/devtools/build/skyframe/state/Lookup.java:148 Lookup.ValueOrException2Lookup
    // Java: com/google/devtools/build/skyframe/state/Lookup.java:206 Lookup.ValueOrException3Lookup
    pub fn look_up_or_throw<T: 'a>(
        &mut self,
        key: SkyKey,
        catch: impl Fn(&SkyError) -> Option<T> + 'a,
        sink: impl FnOnce(Result<SkyValue, T>) + 'a,
    ) {
        let mut sink = Some(sink);
        self.add_lookup(
            key,
            Box::new(move |outcome| match outcome {
                // Java: com/google/devtools/build/skyframe/state/Lookup.java:134 Lookup.ValueOrExceptionLookup.acceptValueInternal
                // Java: com/google/devtools/build/skyframe/state/Lookup.java:186 Lookup.ValueOrException2Lookup.acceptValueInternal
                // Java: com/google/devtools/build/skyframe/state/Lookup.java:249 Lookup.ValueOrException3Lookup.acceptValueInternal
                LookupOutcome::Value(v) => {
                    (sink.take().expect("one result per lookup"))(Ok(v));
                    true
                }
                // Java: com/google/devtools/build/skyframe/state/Lookup.java:139 Lookup.ValueOrExceptionLookup.tryHandleExceptionInternal
                // Java: com/google/devtools/build/skyframe/state/Lookup.java:191 Lookup.ValueOrException2Lookup.tryHandleExceptionInternal
                // Java: com/google/devtools/build/skyframe/state/Lookup.java:254 Lookup.ValueOrException3Lookup.tryHandleExceptionInternal
                LookupOutcome::Exception(e) => match catch(e) {
                    Some(t) => {
                        (sink.take().expect("one result per lookup"))(Err(t));
                        true
                    }
                    None => false,
                },
            }),
        );
    }
}

impl<'a> Tasks<'_, 'a> {
    /// [`Tasks::look_up`] of a typed key: the sink takes the key's value type (Java's sinks cast
    /// the `SkyValue`).
    pub fn look_up_typed<K: Key>(&mut self, key: K, sink: impl FnOnce(Arc<K::Value>) + 'a) {
        self.look_up(SkyKey::new(key), move |v| sink(downcast_value::<K>(v)));
    }

    /// [`Tasks::look_up_or_throw`] of a typed key.
    pub fn look_up_typed_or_throw<K: Key, T: 'a>(
        &mut self,
        key: K,
        catch: impl Fn(&SkyError) -> Option<T> + 'a,
        sink: impl FnOnce(Result<Arc<K::Value>, T>) + 'a,
    ) {
        self.look_up_or_throw(SkyKey::new(key), catch, move |r| {
            sink(r.map(downcast_value::<K>))
        });
    }
}

/// [`QueryDepCallback`] of one lookup: delivers the result, then signals the lookup's parent
/// (Java `Lookup.acceptValue` / `tryHandleException`).
struct LookupCallback<'h, 'a> {
    handler: &'h mut Handler<'a>,
    delivered: bool,
}

impl QueryDepCallback for LookupCallback<'_, '_> {
    // Java: com/google/devtools/build/skyframe/state/Lookup.java:51 Lookup.acceptValue
    fn accept_value(&mut self, _key: &SkyKey, value: SkyValue) {
        let handled = (self.handler)(LookupOutcome::Value(value));
        check_state!(handled, "a value is always handled");
        self.delivered = true;
    }

    // Java: com/google/devtools/build/skyframe/state/Lookup.java:60 Lookup.tryHandleException
    fn try_handle_exception(&mut self, _key: &SkyKey, e: &SkyError) -> bool {
        let handled = (self.handler)(LookupOutcome::Exception(e));
        self.delivered = handled;
        handled
    }
}

/// The callbacks of a grouped request, one per key, addressed by the key's index.
pub trait BatchCallback {
    /// Accepts the value of key `index`.
    fn accept_value(&mut self, index: usize, value: SkyValue);
    /// Offers the exception of key `index`; returns true if it was handled.
    fn try_handle_exception(&mut self, index: usize, e: &SkyError) -> bool;
}

/// The [`QueryDepCallback`] of one key of a [`BatchCallback`].
pub struct Indexed<'c> {
    pub callbacks: &'c mut dyn BatchCallback,
    pub index: usize,
}

impl QueryDepCallback for Indexed<'_> {
    fn accept_value(&mut self, _key: &SkyKey, value: SkyValue) {
        self.callbacks.accept_value(self.index, value);
    }
    fn try_handle_exception(&mut self, _key: &SkyKey, e: &SkyError) -> bool {
        self.callbacks.try_handle_exception(self.index, e)
    }
}

/// What a driver reads from (Java `SkyFunction.LookupEnvironment`): Skyframe's environment, or an
/// [`EnvironmentForUtilities`] outside Skyframe.
// Java: com/google/devtools/build/skyframe/SkyFunction.java:178 SkyFunction.LookupEnvironment
pub trait LookupEnvironment {
    /// Requests one key and offers its result to `callback` (Java's unary `Lookup.doLookup`,
    /// `getValue` / `getValueOrThrow`); false when the result is not available or not handled.
    // Java: com/google/devtools/build/skyframe/state/Lookup.java:48 Lookup.doLookup
    // Java: com/google/devtools/build/skyframe/state/Lookup.java:80 Lookup.ConsumerLookup.doLookup
    // Java: com/google/devtools/build/skyframe/state/Lookup.java:115 Lookup.ValueOrExceptionLookup.doLookup
    // Java: com/google/devtools/build/skyframe/state/Lookup.java:167 Lookup.ValueOrException2Lookup.doLookup
    // Java: com/google/devtools/build/skyframe/state/Lookup.java:229 Lookup.ValueOrException3Lookup.doLookup
    // PORT: Java's subclasses split doLookup by lookup kind over any environment; here each
    // environment's impl is the body, and the lookup kind is the callback it offers to.
    fn look_up_one(
        &mut self,
        key: &SkyKey,
        callback: &mut dyn QueryDepCallback,
    ) -> Result<bool, Interrupted>;

    /// Requests `keys` as one group and offers each result to the callback of its key, in order;
    /// returns, per key, whether the callback took a result (Java `getValuesAndExceptions` then
    /// `queryDep` per lookup).
    fn look_up_batch(
        &mut self,
        keys: &[SkyKey],
        callbacks: &mut dyn BatchCallback,
    ) -> Result<Vec<bool>, Interrupted>;

    /// Offers the results of previously requested `keys` (Java
    /// `getLookupHandleForPreviouslyRequestedDeps` then `queryDep`); an unavailable key is then
    /// requested again (Java `env.getValue(lookup.key())`), so that an error is known as the
    /// child's.
    fn look_up_previously_requested(
        &mut self,
        keys: &[SkyKey],
        callbacks: &mut dyn BatchCallback,
    ) -> Result<Vec<bool>, Interrupted>;
}

impl LookupEnvironment for Environment<'_> {
    fn look_up_one(
        &mut self,
        key: &SkyKey,
        callback: &mut dyn QueryDepCallback,
    ) -> Result<bool, Interrupted> {
        // Java: ConsumerLookup: env.getValue(key); ValueOrExceptionLookup: getValueOrThrow(key,
        // classes), which throws only the classes the lookup handles.
        // PORT: a key that is not done is registered and deferred (`lookup_deferring`), as
        // Java's request returns null for it: the lookup stays pending, and the caller of `drive`
        // completes the deferred deps (`complete_deferred`) where Java's function restarts.
        let result = self
            .lookup_deferring(std::slice::from_ref(key))?
            .get_or_throw_dyn_with(key, |e| callback.try_handle_exception(key, e).then_some(()));
        match result {
            Ok(Some(value)) => {
                callback.accept_value(key, value);
                Ok(true)
            }
            Ok(None) => Ok(false),
            Err(()) => Ok(true),
        }
    }

    fn look_up_batch(
        &mut self,
        keys: &[SkyKey],
        callbacks: &mut dyn BatchCallback,
    ) -> Result<Vec<bool>, Interrupted> {
        // PORT: keys that are not done are deferred (see `look_up_one`).
        let result = self.lookup_deferring(keys)?;
        Ok(query_each(&result, keys, callbacks))
    }

    fn look_up_previously_requested(
        &mut self,
        keys: &[SkyKey],
        callbacks: &mut dyn BatchCallback,
    ) -> Result<Vec<bool>, Interrupted> {
        let result = self.get_lookup_handle_for_previously_requested_deps();
        let taken = query_each(&result, keys, callbacks);
        for (key, took) in keys.iter().zip(&taken) {
            if !*took {
                let _unused = self.get_value_dyn(key)?;
            }
        }
        Ok(taken)
    }
}

fn query_each(
    result: &SkyframeLookupResult,
    keys: &[SkyKey],
    callbacks: &mut dyn BatchCallback,
) -> Vec<bool> {
    keys.iter()
        .enumerate()
        .map(|(index, key)| result.query_dep(key, &mut Indexed { callbacks, index }))
        .collect()
}

/// Drives a [`StateMachine`] tree to completion.
// Java: com/google/devtools/build/skyframe/state/Driver.java:36 Driver
pub struct Driver<'a> {
    state: DriverState<'a>,
}

impl fmt::Debug for Driver<'_> {
    // Java: com/google/devtools/build/skyframe/state/Driver.java:130 Driver.toString
    // Java: com/google/devtools/build/skyframe/state/Lookup.java:275 Lookup.toString
    // PORT: a lookup prints as its key only. Java prints `<Subclass>{parent=..., key=...}`;
    // here a lookup has no subclass (its kind is the handler closure), and its parent is an
    // index into the task tree whose state machine has no printable form.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Driver")
            .field("ready", &self.state.ready)
            .field(
                "newlyAdded",
                &self
                    .state
                    .newly_added
                    .iter()
                    .map(|l| &l.key)
                    .collect::<Vec<_>>(),
            )
            .field(
                "pending",
                &self
                    .state
                    .pending
                    .iter()
                    .map(|l| &l.key)
                    .collect::<Vec<_>>(),
            )
            .finish()
    }
}

impl<'a> Driver<'a> {
    // Java: com/google/devtools/build/skyframe/state/Driver.java:45 Driver.<init>
    pub fn new(root: Box<dyn StateMachine<'a> + 'a>) -> Driver<'a> {
        let mut state = DriverState::default();
        state.nodes.push(TaskTreeNode {
            parent: None,
            state: Some(root),
            pending_child_count: 0,
        });
        state.add_ready(0);
        Driver { state }
    }

    /// Drives the machine as far as possible: true when it is done, false when a lookup's result
    /// is unavailable (an error, or a value Java would find not done yet).
    // Java: com/google/devtools/build/skyframe/state/Driver.java:54 Driver.drive
    pub fn drive(&mut self, env: &mut dyn LookupEnvironment) -> Result<bool, Interrupted> {
        let s = &mut self.state;
        if !s.pending.is_empty() {
            // If pending is non-empty, it means there was a Skyframe restart. Either everything
            // that was pending is available now or we are in error bubbling. In the latter case,
            // this method returns early when it either observes an error or missing value.
            let mut pending = std::mem::take(&mut s.pending);
            let keys: Vec<SkyKey> = pending.iter().map(|l| l.key.clone()).collect();
            let delivered = deliver(env, &keys, &mut pending, true)?;
            let has_exception_or_missing_value = delivered.iter().any(|d| !*d);
            for (lookup, d) in pending.iter().zip(&delivered) {
                if *d {
                    s.signal_child_done_and_enqueue_if_ready(lookup.parent);
                }
            }
            // Failing fast here would make behavior dependent on element ordering and possibly
            // miss errors in error bubbling, so instead, flags the exception and fails after all
            // lookups have been processed.
            // As Java, every lookup stays pending (those that took a result were signalled).
            s.pending = pending;
            if has_exception_or_missing_value {
                return Ok(false);
            }
            s.pending.clear();
        }
        loop {
            // Runs all ready tasks, including ones that may be added during execution.
            while let Some(next) = s.ready.pop_front() {
                s.run(next)?;
            }
            // No more tasks are ready. If there are no newly added lookups, it isn't possible to
            // drive this machine any further.
            if s.newly_added.is_empty() {
                return Ok(s.pending.is_empty()); // If no lookups are pending, the machine is done.
            }
            // Performs lookups for any newly added keys.
            let mut added = std::mem::take(&mut s.newly_added);
            let delivered = if added.len() == 1 {
                // Uses a lower overhead lookup for the unary case.
                let lookup = &mut added[0];
                let mut callback = LookupCallback {
                    handler: &mut lookup.handler,
                    delivered: false,
                };
                let took = env.look_up_one(&lookup.key, &mut callback)?;
                vec![took && callback.delivered]
            } else {
                let keys: Vec<SkyKey> = added.iter().map(|l| l.key.clone()).collect();
                deliver(env, &keys, &mut added, false)?
            };
            for (lookup, d) in added.into_iter().zip(delivered) {
                if d {
                    s.signal_child_done_and_enqueue_if_ready(lookup.parent);
                } else {
                    s.pending.push(lookup); // Unhandled exceptions also end up here.
                }
            }
        }
    }
}

/// Offers the results of `keys` to `lookups` (one per key) through one grouped request (or the
/// previously requested deps), and returns which lookups took a result.
fn deliver(
    env: &mut dyn LookupEnvironment,
    keys: &[SkyKey],
    lookups: &mut [Lookup<'_>],
    previously_requested: bool,
) -> Result<Vec<bool>, Interrupted> {
    struct Lookups<'l, 'a> {
        lookups: &'l mut [Lookup<'a>],
        delivered: Vec<bool>,
    }
    impl BatchCallback for Lookups<'_, '_> {
        // Java: com/google/devtools/build/skyframe/state/Lookup.java:51 Lookup.acceptValue
        fn accept_value(&mut self, index: usize, value: SkyValue) {
            let handled = (self.lookups[index].handler)(LookupOutcome::Value(value));
            check_state!(handled, "a value is always handled");
            self.delivered[index] = true;
        }
        // Java: com/google/devtools/build/skyframe/state/Lookup.java:60 Lookup.tryHandleException
        fn try_handle_exception(&mut self, index: usize, e: &SkyError) -> bool {
            let handled = (self.lookups[index].handler)(LookupOutcome::Exception(e));
            self.delivered[index] = handled;
            handled
        }
    }
    let mut callbacks = Lookups {
        delivered: vec![false; lookups.len()],
        lookups,
    };
    let took = if previously_requested {
        env.look_up_previously_requested(keys, &mut callbacks)?
    } else {
        env.look_up_batch(keys, &mut callbacks)?
    };
    Ok(took
        .into_iter()
        .zip(callbacks.delivered)
        .map(|(t, d)| t && d)
        .collect())
}

/// The value or exception a [`ValueOrExceptionProducer`]'s machine sets.
enum ProducerResult<V, E> {
    Value(V),
    Exception(E),
}

/// The handle of a producer's root machine on the producer's result (Java's protected
/// `setValue` / `setException` / `getException`).
pub struct ProducerSink<V, E>(Rc<RefCell<Option<ProducerResult<V, E>>>>);

impl<V, E> Clone for ProducerSink<V, E> {
    fn clone(&self) -> Self {
        ProducerSink(self.0.clone())
    }
}

impl<V, E: Clone> ProducerSink<V, E> {
    // Java: com/google/devtools/build/skyframe/state/ValueOrExceptionProducer.java:61 ValueOrExceptionProducer.setValue
    pub fn set_value(&self, value: V) {
        *self.0.borrow_mut() = Some(ProducerResult::Value(value));
    }

    // Java: com/google/devtools/build/skyframe/state/ValueOrExceptionProducer.java:65 ValueOrExceptionProducer.setException
    pub fn set_exception(&self, exception: E) {
        *self.0.borrow_mut() = Some(ProducerResult::Exception(exception));
    }

    // Java: com/google/devtools/build/skyframe/state/ValueOrExceptionProducer.java:71 ValueOrExceptionProducer.getException
    pub fn get_exception(&self) -> Option<E> {
        match &*self.0.borrow() {
            Some(ProducerResult::Exception(e)) => Some(e.clone()),
            _ => None,
        }
    }
}

/// The error of [`ValueOrExceptionProducer::try_produce_value`].
#[derive(Debug)]
pub enum ProduceError<E> {
    Interrupted,
    Exception(E),
}

/// A state machine that produces a value or an exception (Java's abstract class: the subclass is
/// the root machine; here `make_root` builds it with the producer's sink).
///
/// The two- and three-exception producers of Java (`ValueOrException2Producer`,
/// `ValueOrException3Producer`) are this producer with `E` an enum of the exception types: their
/// `setExceptionN` / `getExceptionN` are `set_exception` / `get_exception` of a variant.
// Java: com/google/devtools/build/skyframe/state/ValueOrExceptionProducer.java:31 ValueOrExceptionProducer
// Java: com/google/devtools/build/skyframe/state/ValueOrException2Producer.java:30 ValueOrException2Producer
// Java: com/google/devtools/build/skyframe/state/ValueOrException3Producer.java:30 ValueOrException3Producer
pub struct ValueOrExceptionProducer<'a, V, E> {
    driver: Driver<'a>,
    result: ProducerSink<V, E>,
}

impl<'a, V: Clone, E: Clone> ValueOrExceptionProducer<'a, V, E> {
    pub fn new(
        make_root: impl FnOnce(ProducerSink<V, E>) -> Box<dyn StateMachine<'a> + 'a>,
    ) -> ValueOrExceptionProducer<'a, V, E> {
        let result = ProducerSink(Rc::new(RefCell::new(None)));
        ValueOrExceptionProducer {
            driver: Driver::new(make_root(result.clone())),
            result,
        }
    }

    /// Drives the machine: the value once done, `None` while lookups are unavailable; an
    /// exception the machine set is thrown as soon as it is set (even with incomplete deps).
    // Java: com/google/devtools/build/skyframe/state/ValueOrExceptionProducer.java:50 ValueOrExceptionProducer.tryProduceValue
    // Java: com/google/devtools/build/skyframe/state/ValueOrException2Producer.java:46 ValueOrException2Producer.tryProduceValue
    // Java: com/google/devtools/build/skyframe/state/ValueOrException3Producer.java:47 ValueOrException3Producer.tryProduceValue
    pub fn try_produce_value(
        &mut self,
        env: &mut dyn LookupEnvironment,
    ) -> Result<Option<V>, ProduceError<E>> {
        let done = self
            .driver
            .drive(env)
            .map_err(|Interrupted| ProduceError::Interrupted)?;
        match &*self.result.0.borrow() {
            Some(ProducerResult::Exception(e)) => Err(ProduceError::Exception(e.clone())),
            Some(ProducerResult::Value(v)) if done => Ok(Some(v.clone())),
            None if done => panic!("NullPointerException: the producer set no value"),
            _ => Ok(None),
        }
    }
}

// PORT: skipped, the separate accessors of the two- and three-exception producers are the one generic producer's with an enum exception type (see ValueOrExceptionProducer): ValueOrException2Producer.setValue, ValueOrException2Producer.setException1, ValueOrException2Producer.getException1, ValueOrException2Producer.setException2, ValueOrException2Producer.getException2, ValueOrException3Producer.setValue, ValueOrException3Producer.setException1, ValueOrException3Producer.getException1
// PORT: skipped, (as above): ValueOrException3Producer.setException2, ValueOrException3Producer.getException2, ValueOrException3Producer.setException3, ValueOrException3Producer.getException3

/// What [`EnvironmentForUtilities`] knows of a key: its value or its exception.
pub type ValueOrException = Result<SkyValue, SkyError>;

/// A [`LookupEnvironment`] for running state machines outside of Skyframe: results come from a
/// provider instead of Skyframe requests.
// Java: com/google/devtools/build/skyframe/state/EnvironmentForUtilities.java:23 EnvironmentForUtilities
pub struct EnvironmentForUtilities<'p> {
    result_provider: Box<dyn FnMut(&SkyKey) -> Option<ValueOrException> + 'p>,
}

impl<'p> EnvironmentForUtilities<'p> {
    /// `ResultProvider.getValueOrException`: the value or exception of a key, `None` when
    /// unavailable.
    // Java: com/google/devtools/build/skyframe/state/EnvironmentForUtilities.java:43 EnvironmentForUtilities.<init>
    // Java: com/google/devtools/build/skyframe/state/EnvironmentForUtilities.java:38 EnvironmentForUtilities.ResultProvider.getValueOrException
    pub fn new(
        result_provider: impl FnMut(&SkyKey) -> Option<ValueOrException> + 'p,
    ) -> EnvironmentForUtilities<'p> {
        EnvironmentForUtilities {
            result_provider: Box::new(result_provider),
        }
    }

    // Java: com/google/devtools/build/skyframe/state/EnvironmentForUtilities.java:134 EnvironmentForUtilities.queryDep
    fn query_dep(&mut self, key: &SkyKey, callback: &mut dyn QueryDepCallback) -> bool {
        match (self.result_provider)(key) {
            None => false,
            Some(Ok(value)) => {
                callback.accept_value(key, value);
                true
            }
            Some(Err(e)) => callback.try_handle_exception(key, &e),
        }
    }
}

// PORT: skipped, the typed getValue / getValueOrThrow / getOrThrow / getValuesAndExceptions of the utility environment are its query_dep through LookupEnvironment (the only reader is the driver): EnvironmentForUtilities.getValue, EnvironmentForUtilities.getValueOrThrow, EnvironmentForUtilities.getValuesAndExceptions, EnvironmentForUtilities.getLookupHandleForPreviouslyRequestedDeps, EnvironmentForUtilities.getOrThrow
impl LookupEnvironment for EnvironmentForUtilities<'_> {
    fn look_up_one(
        &mut self,
        key: &SkyKey,
        callback: &mut dyn QueryDepCallback,
    ) -> Result<bool, Interrupted> {
        Ok(self.query_dep(key, callback))
    }

    fn look_up_batch(
        &mut self,
        keys: &[SkyKey],
        callbacks: &mut dyn BatchCallback,
    ) -> Result<Vec<bool>, Interrupted> {
        Ok(keys
            .iter()
            .enumerate()
            .map(|(index, key)| self.query_dep(key, &mut Indexed { callbacks, index }))
            .collect())
    }

    fn look_up_previously_requested(
        &mut self,
        keys: &[SkyKey],
        callbacks: &mut dyn BatchCallback,
    ) -> Result<Vec<bool>, Interrupted> {
        self.look_up_batch(keys, callbacks)
    }
}

/// Runs a state machine outside of a `SkyFunction`: the keys it looks up are evaluated by
/// `evaluator` between drives, in rounds. Returns the result of the last evaluation (`None` if
/// there was none).
// Java: com/google/devtools/build/skyframe/state/StateMachineEvaluatorForTesting.java:35 StateMachineEvaluatorForTesting
// Java: com/google/devtools/build/skyframe/state/StateMachineEvaluatorForTesting.java:48 StateMachineEvaluatorForTesting.run
// Java: com/google/devtools/build/skyframe/state/StateMachineEvaluatorForTesting.java:54 StateMachineEvaluatorForTesting.<init>
// Java: com/google/devtools/build/skyframe/state/StateMachineEvaluatorForTesting.java:59 StateMachineEvaluatorForTesting.evaluate
pub fn run_for_testing<'a>(
    root: Box<dyn StateMachine<'a> + 'a>,
    evaluator: &crate::Evaluator,
    context: &crate::EvaluationContext,
) -> Result<Option<crate::EvaluationResult>, Interrupted> {
    let mut driver = Driver::new(root);
    let previous_results: RefCell<std::collections::HashMap<SkyKey, ValueOrException>> =
        RefCell::default();
    let missing: RefCell<Vec<SkyKey>> = RefCell::default();
    let mut result: Option<crate::EvaluationResult> = None;
    let mut has_error = false;
    loop {
        let done = {
            let mut env = EnvironmentForUtilities::new(|key: &SkyKey| {
                if let Some(value) = previous_results.borrow().get(key) {
                    return Some(value.clone());
                }
                missing.borrow_mut().push(key.clone());
                None
            });
            driver.drive(&mut env)?
        };
        if done {
            return Ok(result);
        }
        if has_error {
            return Ok(result); // Exits if there was an error in the previous round.
        }
        let keys = std::mem::take(&mut *missing.borrow_mut());
        let r = evaluator.evaluate(&keys, context)?;
        for key in keys {
            if let Some(value) = r.get_dyn(&key) {
                previous_results.borrow_mut().insert(key, Ok(value.clone()));
                continue;
            }
            // Marks an error. The state machine will run one more time for "error bubbling"
            // before exiting.
            has_error = true;
            if let Some(exception) = r.get_error(&key).and_then(|e| e.get_exception()) {
                previous_results
                    .borrow_mut()
                    .insert(key, Err(exception.clone()));
            }
            // Otherwise, there might be a cycle.
        }
        result = Some(r);
    }
}
