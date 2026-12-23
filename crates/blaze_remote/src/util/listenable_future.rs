//! Guava's `ListenableFuture`, `AbstractFuture`, `SettableFuture` and the parts of `Futures` that
//! `TaskDeduplicator` and its test use.
//!
//! PORT: Guava classes `ListenableFuture`, `AbstractFuture`, `SettableFuture` and `Futures`,
//! behaviour from their documented contract; not a port of their source (the pinned Bazel tree has
//! no Guava source). What is here: `set`, `setException`, `setFuture` (with the
//! cancellation of this future forwarded to the future it was set from), `cancel`, `addListener`
//! with `directExecutor()`, `isDone`, `isCancelled`, `get`, `Futures.getDone`,
//! `Futures.immediateFuture` and `Futures.immediateCancelledFuture`, and `Awaited`, the Rust glue that
//! awaits a future. A `setFuture` on a future that was cancelled first cancels the future it is
//! given, with the flag of that first cancel. Left out: `get` with a
//! timeout, listeners on an executor other than the direct one, `wasInterrupted`,
//! `interruptTask` (a Rust thread cannot be interrupted) and `toString` with its
//! `pendingToString` hook. `get` does not throw `InterruptedException`: a Rust thread cannot be
//! interrupted while it waits.

use std::sync::Arc;

use parking_lot::{Condvar, Mutex};

/// The cause of a failed future: the `Throwable` given to `setException`, shared so that every
/// caller sees the same instance (`Arc::ptr_eq`).
pub type Cause = Arc<dyn std::error::Error + Send + Sync + 'static>;

/// What `get` throws: `ExecutionException` (with its cause) or `CancellationException`.
#[derive(Clone, Debug)]
pub enum FutureError {
    /// `ExecutionException`: the future failed with `cause`.
    Execution(Cause),
    /// `CancellationException`: the future was cancelled.
    Cancelled,
}

impl std::fmt::Display for FutureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FutureError::Execution(cause) => {
                write!(f, "java.util.concurrent.ExecutionException: {cause}")
            }
            FutureError::Cancelled => f.write_str("java.util.concurrent.CancellationException"),
        }
    }
}

impl std::error::Error for FutureError {}

/// A listener run when a future completes: `addListener(listener, directExecutor())`.
pub type Listener = Box<dyn FnOnce() + Send + 'static>;

/// `com.google.common.util.concurrent.ListenableFuture<V>`.
// PORT: Guava class ListenableFuture, behaviour from its documented contract; not a port of its source
pub trait ListenableFuture<V>: Send + Sync {
    /// `cancel(mayInterruptIfRunning)`: `true` if this call cancelled the future.
    fn cancel(&self, may_interrupt_if_running: bool) -> bool;

    /// `addListener(listener, directExecutor())`: runs `listener` once the future is done, on the
    /// thread that completes it, or at once on this thread if it is done already. Listeners run
    /// first added, first run.
    fn add_listener(&self, listener: Listener);

    /// `isDone()`.
    fn is_done(&self) -> bool;

    /// `isCancelled()`.
    fn is_cancelled(&self) -> bool;

    /// `get()`: waits until the future is done, then its value or why it has none.
    fn get(&self) -> Result<V, FutureError>;

    /// The outcome if the future is done, else `None` (what `Futures.getDone` reads).
    fn outcome_if_done(&self) -> Option<Result<V, FutureError>>;
}

/// `Futures.getDone(future)`: the outcome of a future that is done.
///
/// Panics with `IllegalStateException` when the future is not done.
// PORT: Guava method Futures.getDone, behaviour from its documented contract; not a port of its source
pub fn get_done<V>(future: &dyn ListenableFuture<V>) -> Result<V, FutureError> {
    match future.outcome_if_done() {
        Some(outcome) => outcome,
        // PORT: Guava ends this message with the future's `toString()`, which is not ported; the
        // tail ": not done" is Blaze's own.
        None => panic!("IllegalStateException: Future was expected to be done: not done"),
    }
}

/// `Futures.immediateFuture(value)`.
// PORT: Guava method Futures.immediateFuture, behaviour from its documented contract; not a port of its source
pub fn immediate_future<V: Clone + Send + Sync + 'static>(
    value: V,
) -> Arc<dyn ListenableFuture<V>> {
    let future = SettableFuture::create();
    future.set(value);
    future
}

/// `Futures.immediateCancelledFuture()`.
// PORT: Guava method Futures.immediateCancelledFuture, behaviour from its documented contract; not a port of its source
pub fn immediate_cancelled_future<V: Clone + Send + Sync + 'static>() -> Arc<dyn ListenableFuture<V>>
{
    let future = SettableFuture::<V>::create();
    future.cancel(false);
    future
}

enum Outcome<V> {
    Pending,
    /// `setFuture(future)` was called and `future` is not done yet.
    SetFuture(Arc<dyn ListenableFuture<V>>),
    Value(V),
    Failure(Cause),
    /// Cancelled, with the `mayInterruptIfRunning` of the cancel that did it (handed on to a
    /// future given to `setFuture` afterwards).
    Cancelled(bool),
}

struct State<V> {
    outcome: Outcome<V>,
    listeners: Vec<Listener>,
}

/// `com.google.common.util.concurrent.AbstractFuture<V>`: the state a future completes once,
/// with listeners and waiters.
// PORT: Guava class AbstractFuture, behaviour from its documented contract; not a port of its source
pub struct AbstractFuture<V> {
    state: Mutex<State<V>>,
    done: Condvar,
}

impl<V: Clone + Send + Sync + 'static> AbstractFuture<V> {
    /// A pending future.
    pub fn new() -> AbstractFuture<V> {
        AbstractFuture {
            state: Mutex::new(State {
                outcome: Outcome::Pending,
                listeners: Vec::new(),
            }),
            done: Condvar::new(),
        }
    }

    /// Completes the future with `outcome` when `may_complete` accepts its present state, then
    /// wakes the waiters and runs the listeners (outside the lock). `true` if it completed it.
    fn complete_if(
        &self,
        may_complete: impl FnOnce(&Outcome<V>) -> bool,
        outcome: Outcome<V>,
    ) -> (bool, Option<Arc<dyn ListenableFuture<V>>>) {
        let (listeners, propagate_to) = {
            let mut state = self.state.lock();
            if !may_complete(&state.outcome) {
                return (false, None);
            }
            let previous = std::mem::replace(&mut state.outcome, outcome);
            let propagate_to = match previous {
                Outcome::SetFuture(future) => Some(future),
                _ => None,
            };
            (std::mem::take(&mut state.listeners), propagate_to)
        };
        self.done.notify_all();
        for listener in listeners {
            listener();
        }
        (true, propagate_to)
    }

    /// `set(value)`: `false` if the future is done or was given a future by `setFuture`.
    pub fn set(&self, value: V) -> bool {
        self.complete_if(|o| matches!(o, Outcome::Pending), Outcome::Value(value))
            .0
    }

    /// `setException(throwable)`: `false` if the future is done or was given a future by
    /// `setFuture`.
    pub fn set_exception(&self, cause: Cause) -> bool {
        self.complete_if(|o| matches!(o, Outcome::Pending), Outcome::Failure(cause))
            .0
    }

    /// `setFuture(future)`: completes this future with the outcome of `future` once that is done,
    /// and forwards a cancellation of this future to `future`. `false` if this future is done or
    /// was already given a future; when this future was cancelled, `future` is cancelled too,
    /// with the same `mayInterruptIfRunning`.
    pub fn set_future(self: &Arc<Self>, future: Arc<dyn ListenableFuture<V>>) -> bool {
        if future.is_done() {
            // A cancel of a done `future` would change nothing, so a cancelled `self` only
            // returns `false` here.
            let outcome = outcome_of(future.as_ref());
            return self
                .complete_if(|o| matches!(o, Outcome::Pending), outcome)
                .0;
        }
        let cancelled_with = {
            let mut state = self.state.lock();
            let cancelled_with = match &state.outcome {
                Outcome::Pending => None,
                Outcome::Cancelled(may_interrupt_if_running) => Some(*may_interrupt_if_running),
                _ => return false,
            };
            if cancelled_with.is_none() {
                state.outcome = Outcome::SetFuture(future.clone());
            }
            cancelled_with
        };
        if let Some(may_interrupt_if_running) = cancelled_with {
            future.cancel(may_interrupt_if_running);
            return false;
        }
        let owner = self.clone();
        let source = future.clone();
        future.add_listener(Box::new(move || {
            let outcome = outcome_of(source.as_ref());
            owner.complete_if(
                |o| matches!(o, Outcome::SetFuture(f) if Arc::ptr_eq(f, &source)),
                outcome,
            );
        }));
        true
    }
}

/// The outcome a done `future` hands to the future it was set to (`getFutureValue`).
fn outcome_of<V>(future: &dyn ListenableFuture<V>) -> Outcome<V> {
    match get_done(future) {
        Ok(value) => Outcome::Value(value),
        Err(FutureError::Execution(cause)) => Outcome::Failure(cause),
        Err(FutureError::Cancelled) => Outcome::Cancelled(false),
    }
}

impl<V: Clone + Send + Sync + 'static> Default for AbstractFuture<V> {
    fn default() -> Self {
        AbstractFuture::new()
    }
}

impl<V: Clone + Send + Sync + 'static> ListenableFuture<V> for AbstractFuture<V> {
    fn cancel(&self, may_interrupt_if_running: bool) -> bool {
        let (cancelled, propagate_to) = self.complete_if(
            |o| matches!(o, Outcome::Pending | Outcome::SetFuture(_)),
            Outcome::Cancelled(may_interrupt_if_running),
        );
        if let Some(future) = propagate_to {
            future.cancel(may_interrupt_if_running);
        }
        cancelled
    }

    fn add_listener(&self, listener: Listener) {
        {
            let mut state = self.state.lock();
            if matches!(state.outcome, Outcome::Pending | Outcome::SetFuture(_)) {
                state.listeners.push(listener);
                return;
            }
        }
        listener();
    }

    fn is_done(&self) -> bool {
        !matches!(
            self.state.lock().outcome,
            Outcome::Pending | Outcome::SetFuture(_)
        )
    }

    fn is_cancelled(&self) -> bool {
        matches!(self.state.lock().outcome, Outcome::Cancelled(_))
    }

    fn get(&self) -> Result<V, FutureError> {
        let mut state = self.state.lock();
        loop {
            match &state.outcome {
                Outcome::Pending | Outcome::SetFuture(_) => self.done.wait(&mut state),
                Outcome::Value(value) => return Ok(value.clone()),
                Outcome::Failure(cause) => return Err(FutureError::Execution(cause.clone())),
                Outcome::Cancelled(_) => return Err(FutureError::Cancelled),
            }
        }
    }

    fn outcome_if_done(&self) -> Option<Result<V, FutureError>> {
        match &self.state.lock().outcome {
            Outcome::Pending | Outcome::SetFuture(_) => None,
            Outcome::Value(value) => Some(Ok(value.clone())),
            Outcome::Failure(cause) => Some(Err(FutureError::Execution(cause.clone()))),
            Outcome::Cancelled(_) => Some(Err(FutureError::Cancelled)),
        }
    }
}

/// `com.google.common.util.concurrent.SettableFuture<V>`: an `AbstractFuture` whose `set`,
/// `setException` and `setFuture` are public.
// PORT: Guava class SettableFuture, behaviour from its documented contract; not a port of its source
pub type SettableFuture<V> = AbstractFuture<V>;

impl<V: Clone + Send + Sync + 'static> AbstractFuture<V> {
    /// `SettableFuture.create()`.
    pub fn create() -> Arc<SettableFuture<V>> {
        Arc::new(AbstractFuture::new())
    }
}

/// Awaits a `ListenableFuture` from async code: the outcome once the future is done.
///
/// PORT: Rust only, no Guava counterpart. Java chains futures with `transform` and `allAsList`,
/// and cancelling the aggregate cancels its inputs with the same `mayInterruptIfRunning`. Here
/// awaiting is the chain and dropping is that cancel: an `Awaited` dropped before its future
/// is done calls `cancel(true)` on it (an interrupted `getFromFuture` cancels with `true`).
/// `detach` drops that link for a future the caller stops waiting for without cancelling it, as
/// a failed `allAsList` leaves its other inputs running.
pub struct Awaited<V> {
    future: Arc<dyn ListenableFuture<V>>,
    waker: Arc<Mutex<Option<std::task::Waker>>>,
    listening: bool,
    finished: bool,
    cancel_on_drop: bool,
}

impl<V> Awaited<V> {
    pub fn new(future: Arc<dyn ListenableFuture<V>>) -> Awaited<V> {
        Awaited {
            future,
            waker: Arc::new(Mutex::new(None)),
            listening: false,
            finished: false,
            cancel_on_drop: true,
        }
    }

    /// Stops waiting without cancelling: dropping `self` then leaves the future alone.
    pub fn detach(&mut self) {
        self.cancel_on_drop = false;
    }
}

impl<V: Clone + Send + Sync + 'static> std::future::Future for Awaited<V> {
    type Output = Result<V, FutureError>;

    fn poll(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<V, FutureError>> {
        let this = &mut *self;
        if let Some(outcome) = this.future.outcome_if_done() {
            this.finished = true;
            return std::task::Poll::Ready(outcome);
        }
        *this.waker.lock() = Some(cx.waker().clone());
        if !this.listening {
            this.listening = true;
            let waker = this.waker.clone();
            this.future.add_listener(Box::new(move || {
                if let Some(waker) = waker.lock().take() {
                    waker.wake();
                }
            }));
        }
        // The future may have completed before the waker was stored.
        match this.future.outcome_if_done() {
            Some(outcome) => {
                this.finished = true;
                std::task::Poll::Ready(outcome)
            }
            None => std::task::Poll::Pending,
        }
    }
}

impl<V> Drop for Awaited<V> {
    fn drop(&mut self) {
        if !self.finished && self.cancel_on_drop {
            self.future.cancel(true);
        }
    }
}
