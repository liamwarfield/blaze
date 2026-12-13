//! Guava's `ListenableFuture` and `SettableFuture`, as far as `QuiescingExecutor.dependOnFuture`
//! uses them.
//!
//! PORT: Guava interface `ListenableFuture` and class `SettableFuture`, behaviour from their
//! documented contract; not a port of their source. `AbstractQueueVisitor.dependOnFuture` calls
//! `cancel(true)` and `addListener(listener, directExecutor())`; its test calls
//! `SettableFuture.create`, `set` and `isCancelled`. Those, with `isDone`, are what is here.
//! Left out: `get` (with and without a timeout), `setException`, `setFuture`, listeners on an
//! executor other than the direct one, and the value itself (a future here only completes).

use std::sync::Arc;

use parking_lot::Mutex;

/// A listener run when a future completes: `addListener(listener, directExecutor())`.
pub type Listener = Box<dyn FnOnce() + Send + 'static>;

/// `com.google.common.util.concurrent.ListenableFuture`, as `dependOnFuture` needs it.
// PORT: Guava class ListenableFuture, behaviour from its documented contract; not a port of its source
pub trait ListenableFuture: Send + Sync {
    /// `cancel(mayInterruptIfRunning)`: completes the future as cancelled unless it is done;
    /// `true` if this call cancelled it.
    fn cancel(&self, may_interrupt_if_running: bool) -> bool;

    /// `addListener(listener, directExecutor())`: runs `listener` once the future is done, on
    /// the thread that completes it, or at once on this thread if it is done already.
    fn add_listener(&self, listener: Listener);

    /// `isDone()`.
    fn is_done(&self) -> bool;

    /// `isCancelled()`.
    fn is_cancelled(&self) -> bool;
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Completion {
    Pending,
    Set,
    Cancelled,
}

struct State {
    completion: Completion,
    listeners: Vec<Listener>,
}

/// `com.google.common.util.concurrent.SettableFuture`.
// PORT: Guava class SettableFuture, behaviour from its documented contract; not a port of its source
pub struct SettableFuture {
    state: Mutex<State>,
}

impl SettableFuture {
    /// `SettableFuture.create()`.
    pub fn create() -> Arc<SettableFuture> {
        Arc::new(SettableFuture {
            state: Mutex::new(State {
                completion: Completion::Pending,
                listeners: Vec::new(),
            }),
        })
    }

    /// `set(value)`: completes the future unless it is done; `true` if this call completed it.
    pub fn set(&self) -> bool {
        self.complete(Completion::Set)
    }

    fn complete(&self, completion: Completion) -> bool {
        let listeners = {
            let mut s = self.state.lock();
            if s.completion != Completion::Pending {
                return false;
            }
            s.completion = completion;
            std::mem::take(&mut s.listeners)
        };
        for listener in listeners {
            listener();
        }
        true
    }
}

impl ListenableFuture for SettableFuture {
    fn cancel(&self, _may_interrupt_if_running: bool) -> bool {
        // A `SettableFuture` runs nothing, so there is nothing to interrupt.
        self.complete(Completion::Cancelled)
    }

    fn add_listener(&self, listener: Listener) {
        let mut s = self.state.lock();
        if s.completion == Completion::Pending {
            s.listeners.push(listener);
            return;
        }
        drop(s);
        listener();
    }

    fn is_done(&self) -> bool {
        self.state.lock().completion != Completion::Pending
    }

    fn is_cancelled(&self) -> bool {
        self.state.lock().completion == Completion::Cancelled
    }
}
