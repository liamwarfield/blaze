//! Port of `com.google.devtools.build.lib.concurrent.TaskDeduplicator`.
// PORT: `lib/concurrent` is ported in blaze_util, but this class is here: at the pin its only
// users are `remote/merkletree/MerkleTreeComputer.java` and
// `remote/RemoteExternalOverlayFileSystem.java`, and the `ListenableFuture` it hands out is
// `util::listenable_future` of this crate.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

use parking_lot::Mutex;

use super::listenable_future::{AbstractFuture, FutureError, ListenableFuture, Listener, get_done};

/// Runs tasks keyed by `K` so that callers asking for the same key share one execution, as long
/// as each caller's `can_join` accepts the attributes `A` the ongoing execution was started with.
/// A returned future can be cancelled on its own; the task is cancelled only once every caller
/// of its execution has cancelled.
///
/// `task_supplier` and `can_join` run while the map of ongoing executions is locked: they must be
/// cheap, must not block and must not call back into this deduplicator (that deadlocks).
///
/// PORT: `inFlightTasks` is a `ConcurrentHashMap` whose `compute` locks one bin; here one lock
/// covers the whole map. A `@Nullable` attribute is an `Option` in `A` where a caller needs one;
/// `Void` attributes are `()`.
// Java: com/google/devtools/build/lib/concurrent/TaskDeduplicator.java:60 TaskDeduplicator
pub struct TaskDeduplicator<K, A, V> {
    in_flight_tasks: Arc<Mutex<HashMap<K, Arc<RefcountedFuture<A, V>>>>>,
}

impl<K, A, V> Default for TaskDeduplicator<K, A, V> {
    fn default() -> Self {
        TaskDeduplicator {
            in_flight_tasks: Arc::new(Mutex::new(HashMap::new())),
        }
    }
}

impl<K, A, V> TaskDeduplicator<K, A, V>
where
    K: Eq + Hash + Clone + Send + Sync + 'static,
    A: Send + Sync + 'static,
    V: Clone + Send + Sync + 'static,
{
    /// `new TaskDeduplicator<>()`.
    pub fn new() -> Self {
        Self::default()
    }

    /// `execute(key, attributes, canJoin, taskSupplier)`: a future for the ongoing execution for
    /// `key` if `can_join` accepts its attributes, else for a new execution started with
    /// `attributes`. A new execution replaces the ongoing one as the one later callers can join;
    /// the replaced one keeps running for the callers that joined it.
    ///
    /// `task_supplier` is called at most once, and only when no ongoing execution is joined. A
    /// panic in it propagates to the caller and leaves the map as it was.
    // Java: com/google/devtools/build/lib/concurrent/TaskDeduplicator.java:76 TaskDeduplicator.execute
    pub fn execute(
        &self,
        key: K,
        attributes: A,
        can_join: impl Fn(&A) -> bool,
        task_supplier: impl FnOnce() -> Arc<dyn ListenableFuture<V>>,
    ) -> Arc<dyn ListenableFuture<V>> {
        let mut is_new_holder = false;
        let future = {
            let mut in_flight_tasks = self.in_flight_tasks.lock();
            let joined = match in_flight_tasks.get(&key) {
                Some(ongoing_execution)
                    if can_join(&ongoing_execution.attributes) && ongoing_execution.retain() =>
                {
                    Some(ongoing_execution.clone())
                }
                _ => None,
            };
            match joined {
                Some(ongoing_execution) => ongoing_execution,
                None => {
                    is_new_holder = true;
                    let future = RefcountedFuture::new(attributes, task_supplier());
                    in_flight_tasks.insert(key.clone(), future.clone());
                    future
                }
            }
        };
        if is_new_holder {
            let in_flight_tasks = self.in_flight_tasks.clone();
            let registered = future.clone();
            future.add_listener(Box::new(move || {
                // `inFlightTasks.remove(key, future)`: only if the key still maps to this one.
                let mut in_flight_tasks = in_flight_tasks.lock();
                if in_flight_tasks
                    .get(&key)
                    .is_some_and(|ongoing| Arc::ptr_eq(ongoing, &registered))
                {
                    in_flight_tasks.remove(&key);
                }
            }));
        }
        IndividuallyCancelableFuture::wrap(future)
    }

    /// `ongoingExecutionForTesting(key)`.
    // Java: com/google/devtools/build/lib/concurrent/TaskDeduplicator.java:102 TaskDeduplicator.ongoingExecutionForTesting
    pub fn ongoing_execution_for_testing(&self, key: &K) -> Option<Arc<RefcountedFuture<A, V>>> {
        self.in_flight_tasks.lock().get(key).cloned()
    }
}

/// A future that completes with the outcome of its delegate and is cancelled only when `cancel`
/// has been called one more time than `retain`.
///
/// PORT: skipped, TaskDeduplicator.RefcountedFuture.pendingToString: only Guava's `toString`
/// reads it, and no `toString` is ported.
// Java: com/google/devtools/build/lib/concurrent/TaskDeduplicator.java:111 TaskDeduplicator.RefcountedFuture
pub struct RefcountedFuture<A, V> {
    attributes: A,
    /// The `AbstractFuture` this class extends (`super`).
    base: Arc<AbstractFuture<V>>,
    /// 1 at first, incremented by `retain`; once 0 it stays 0.
    refcount: AtomicI32,
    may_interrupt_if_running: AtomicBool,
}

impl<A, V: Clone + Send + Sync + 'static> RefcountedFuture<A, V> {
    /// `new RefcountedFuture(attributes, delegate)`: completes with the delegate's outcome and
    /// forwards its own cancellation to the delegate (`setFuture(delegate)`).
    // Java: com/google/devtools/build/lib/concurrent/TaskDeduplicator.java:119 TaskDeduplicator.RefcountedFuture.<init>
    fn new(attributes: A, delegate: Arc<dyn ListenableFuture<V>>) -> Arc<RefcountedFuture<A, V>> {
        let base = Arc::new(AbstractFuture::new());
        base.set_future(delegate);
        Arc::new(RefcountedFuture {
            attributes,
            base,
            refcount: AtomicI32::new(1),
            may_interrupt_if_running: AtomicBool::new(true),
        })
    }

    /// `attributes()`: the attributes this execution was started with.
    // Java: com/google/devtools/build/lib/concurrent/TaskDeduplicator.java:129 TaskDeduplicator.RefcountedFuture.attributes
    pub fn attributes(&self) -> &A {
        &self.attributes
    }

    /// `retain()`: `true` if the future was retained (it is not when the count already reached 0).
    // Java: com/google/devtools/build/lib/concurrent/TaskDeduplicator.java:153 TaskDeduplicator.RefcountedFuture.retain
    fn retain(&self) -> bool {
        let previous = self
            .refcount
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |old_count| {
                Some(if old_count >= 1 { old_count + 1 } else { 0 })
            })
            .unwrap_or_else(|v| v);
        let updated = if previous >= 1 { previous + 1 } else { 0 };
        updated != 0
    }

    /// `activeUses()`: how many callers are still interested in this execution.
    // Java: com/google/devtools/build/lib/concurrent/TaskDeduplicator.java:159 TaskDeduplicator.RefcountedFuture.activeUses
    pub fn active_uses(&self) -> i32 {
        self.refcount.load(Ordering::SeqCst)
    }
}

impl<A: Send + Sync, V: Clone + Send + Sync + 'static> ListenableFuture<V>
    for RefcountedFuture<A, V>
{
    // Java: com/google/devtools/build/lib/concurrent/TaskDeduplicator.java:134 TaskDeduplicator.RefcountedFuture.cancel
    fn cancel(&self, may_interrupt_if_running: bool) -> bool {
        if !may_interrupt_if_running {
            self.may_interrupt_if_running.store(false, Ordering::SeqCst);
        }
        // The store above comes before this update, which comes before the one that reaches 0:
        // the caller that sees 0 also sees every other caller's request not to interrupt.
        let previous = self
            .refcount
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |old_count| {
                Some(if old_count >= 1 { old_count - 1 } else { 0 })
            })
            .unwrap_or_else(|v| v);
        let updated = if previous >= 1 { previous - 1 } else { 0 };
        if updated == 0 {
            return self
                .base
                .cancel(self.may_interrupt_if_running.load(Ordering::SeqCst));
        }
        false
    }

    fn add_listener(&self, listener: Listener) {
        self.base.add_listener(listener)
    }

    fn is_done(&self) -> bool {
        self.base.is_done()
    }

    fn is_cancelled(&self) -> bool {
        self.base.is_cancelled()
    }

    fn get(&self) -> Result<V, FutureError> {
        self.base.get()
    }

    fn outcome_if_done(&self) -> Option<Result<V, FutureError>> {
        self.base.outcome_if_done()
    }
}

/// A future that forwards cancellation to its delegate but is cancelled itself even when the
/// delegate is not.
///
/// PORT: skipped, TaskDeduplicator.IndividuallyCancelableFuture.pendingToString: only Guava's
/// `toString` reads it, and no `toString` is ported.
// Java: com/google/devtools/build/lib/concurrent/TaskDeduplicator.java:168 TaskDeduplicator.IndividuallyCancelableFuture
struct IndividuallyCancelableFuture<A, V> {
    /// The `AbstractFuture` this class extends (`super`).
    base: AbstractFuture<V>,
    delegate: Arc<RefcountedFuture<A, V>>,
}

impl<A: Send + Sync + 'static, V: Clone + Send + Sync + 'static>
    IndividuallyCancelableFuture<A, V>
{
    // Java: com/google/devtools/build/lib/concurrent/TaskDeduplicator.java:172 TaskDeduplicator.IndividuallyCancelableFuture.wrap
    fn wrap(delegate: Arc<RefcountedFuture<A, V>>) -> Arc<dyn ListenableFuture<V>> {
        // Java: com/google/devtools/build/lib/concurrent/TaskDeduplicator.java:178 TaskDeduplicator.IndividuallyCancelableFuture.<init>
        let wrapped_future = Arc::new(IndividuallyCancelableFuture {
            base: AbstractFuture::new(),
            delegate: delegate.clone(),
        });
        let listener = wrapped_future.clone();
        delegate.add_listener(Box::new(move || listener.run()));
        wrapped_future
    }

    /// `run()`: copies the delegate's outcome. Not by `setFuture`: when this future is already
    /// cancelled, `setFuture` would cancel the delegate once more and so release a second
    /// reference for this one caller.
    // Java: com/google/devtools/build/lib/concurrent/TaskDeduplicator.java:183 TaskDeduplicator.IndividuallyCancelableFuture.run
    fn run(&self) {
        match get_done(self.delegate.as_ref()) {
            Ok(value) => {
                self.base.set(value);
            }
            Err(FutureError::Execution(cause)) => {
                self.base.set_exception(cause);
            }
            // Every caller cancelled (this future is then cancelled already), or the task ended
            // as cancelled by itself, for example when its executor shut down.
            Err(FutureError::Cancelled) => {
                self.base.cancel(false);
            }
        }
    }
}

impl<A: Send + Sync + 'static, V: Clone + Send + Sync + 'static> ListenableFuture<V>
    for IndividuallyCancelableFuture<A, V>
{
    // Java: com/google/devtools/build/lib/concurrent/TaskDeduplicator.java:199 TaskDeduplicator.IndividuallyCancelableFuture.cancel
    fn cancel(&self, may_interrupt_if_running: bool) -> bool {
        let did_cancel = self.base.cancel(may_interrupt_if_running);
        if did_cancel {
            self.delegate.cancel(may_interrupt_if_running);
        }
        did_cancel
    }

    fn add_listener(&self, listener: Listener) {
        self.base.add_listener(listener)
    }

    fn is_done(&self) -> bool {
        self.base.is_done()
    }

    fn is_cancelled(&self) -> bool {
        self.base.is_cancelled()
    }

    fn get(&self) -> Result<V, FutureError> {
        self.base.get()
    }

    fn outcome_if_done(&self) -> Option<Result<V, FutureError>> {
        self.base.outcome_if_done()
    }
}
