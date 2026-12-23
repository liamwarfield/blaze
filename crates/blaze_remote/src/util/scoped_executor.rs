//! A fixed pool of threads, scoped to one call, that runs futures borrowing that call's inputs:
//! the stand-in for `MerkleTreeComputer.MERKLE_TREE_BUILD_POOL` and `Futures.submitAsync` on it.
//!
//! PORT: Java's pool is one process-wide fixed pool; its tasks reach the inputs of the call that
//! started them through the garbage collector, so they outlive that call. Here the inputs are
//! borrows, so the pool belongs to one call: it is opened inside a `std::thread::scope`, and the
//! scope does not end before every task started in it has finished, which is what lets a task
//! borrow the call's inputs without `unsafe`. Owned (`'static`) inputs from blaze_exec's spawn
//! runners would allow Java's single pool and remove this (option A of the plan of 2026-12-22).
//!
//! Threads are started on demand, up to `max_threads`. A task holds a thread only while it is
//! polled: a task that waits for another task's future returns `Pending` and frees the thread
//! (as Java's tasks chain with `transform` and never block a pool thread on another task), so a
//! parent waiting on its children cannot starve them. A task stays on the thread that first
//! polled it (its future need not be `Send`); a wake-up queues it for that thread.

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll, Wake, Waker};

use blaze_util::thread_interrupt::{self, ThreadInterrupt};
use futures::future::LocalBoxFuture;
use parking_lot::{Condvar, Mutex};

use super::listenable_future::{AbstractFuture, Cause, FutureError, ListenableFuture, Listener};

/// A task as the pool runs it: a future polled on one thread until it is done.
type LocalTask<'scope> = Pin<Box<dyn Future<Output = ()> + 'scope>>;

/// What the thread that takes a new task calls to make its future.
type Starter<'scope> = Box<dyn FnOnce() -> LocalTask<'scope> + Send + 'scope>;

/// Starts a scoped thread (`std::thread::Scope::spawn`), with the scope's second lifetime hidden.
trait ThreadStarter<'scope>: Sync {
    fn start(&'scope self, name: String, body: Box<dyn FnOnce() + Send + 'scope>);
}

impl<'scope, 'env> ThreadStarter<'scope> for std::thread::Scope<'scope, 'env> {
    fn start(&'scope self, name: String, body: Box<dyn FnOnce() + Send + 'scope>) {
        std::thread::Builder::new()
            .name(name)
            .spawn_scoped(self, body)
            .expect("cannot start a Merkle tree build thread");
    }
}

/// The pool's bookkeeping; it holds no borrowed data, so wakers (which must be `'static`) can
/// reach it.
#[derive(Default)]
struct SignalState {
    /// Per thread, the ids of its tasks that were woken.
    ready: Vec<VecDeque<usize>>,
    /// New tasks no thread took yet.
    injected: usize,
    /// Tasks not finished yet (new ones included).
    live: usize,
    /// Threads waiting for work.
    idle: usize,
    /// Threads started.
    threads: usize,
    /// No more tasks come from the call itself; the threads end once `live` is 0.
    closed: bool,
}

#[derive(Default)]
struct Signal {
    state: Mutex<SignalState>,
    changed: Condvar,
}

struct Shared<'scope> {
    starter: &'scope dyn ThreadStarter<'scope>,
    /// New tasks, oldest first; `SignalState::injected` counts them.
    inject: Mutex<VecDeque<Starter<'scope>>>,
    signal: Arc<Signal>,
    max_threads: usize,
    thread_name_prefix: String,
}

/// A handle on the pool of one scope; clones share it.
#[derive(Clone)]
pub struct ScopedExecutor<'scope> {
    shared: Arc<Shared<'scope>>,
}

impl<'scope> ScopedExecutor<'scope> {
    /// A pool inside `scope` of at most `max_threads` threads named `<prefix>N` (N from 0, as
    /// `Thread.ofPlatform().name(prefix, 0)` names them).
    pub fn new<'env>(
        scope: &'scope std::thread::Scope<'scope, 'env>,
        max_threads: usize,
        thread_name_prefix: &str,
    ) -> ScopedExecutor<'scope> {
        assert!(max_threads > 0, "IllegalArgumentException");
        ScopedExecutor {
            shared: Arc::new(Shared {
                starter: scope,
                inject: Mutex::new(VecDeque::new()),
                signal: Arc::new(Signal::default()),
                max_threads,
                thread_name_prefix: thread_name_prefix.to_string(),
            }),
        }
    }

    /// Queues a task; a thread is started for it when none is idle and fewer than
    /// `max_threads` run. Cheap and never blocks (it may run while `TaskDeduplicator` holds its
    /// map lock).
    fn spawn(&self, start: impl FnOnce() -> LocalTask<'scope> + Send + 'scope) {
        let shared = &self.shared;
        shared.inject.lock().push_back(Box::new(start));
        let new_thread = {
            let mut state = shared.signal.state.lock();
            state.injected += 1;
            state.live += 1;
            if state.idle == 0 && state.threads < shared.max_threads {
                state.threads += 1;
                state.ready.push(VecDeque::new());
                Some(state.threads - 1)
            } else {
                None
            }
        };
        shared.signal.changed.notify_all();
        if let Some(number) = new_thread {
            let worker_shared = shared.clone();
            shared.starter.start(
                format!("{}{number}", shared.thread_name_prefix),
                Box::new(move || run_worker(&worker_shared, number)),
            );
        }
    }

    /// `Futures.submitAsync(callable, executor)`: a future for the outcome of the future that
    /// `callable` makes, run on this pool unless the future was cancelled first.
    ///
    /// Cancelling the returned future ends the task at its next poll; with
    /// `mayInterruptIfRunning`, the thread polling it at that moment is interrupted
    /// (`TrustedListenableFutureTask.interruptTask`). A panic in the task fails the future with a
    /// [`TaskPanic`] (an unchecked exception in the callable fails the future in Java).
    ///
    /// PORT: Guava method Futures.submitAsync, behaviour from its documented contract; not a
    /// port of its source.
    pub fn submit_async<V: Clone + Send + Sync + 'static>(
        &self,
        callable: impl FnOnce() -> LocalBoxFuture<'scope, Result<V, Cause>> + Send + 'scope,
    ) -> Arc<dyn ListenableFuture<V>> {
        let future = Arc::new(TaskFuture::new());
        let task_future = future.clone();
        self.spawn(move || {
            Box::pin(RunTask {
                future: task_future,
                callable: Some(Box::new(callable)),
                running: None,
            })
        });
        future
    }

    /// The call is done submitting; the pool's threads end once every task has finished (the
    /// enclosing `std::thread::scope` waits for them).
    pub fn close(&self) {
        self.shared.signal.state.lock().closed = true;
        self.shared.signal.changed.notify_all();
    }

    /// A guard that calls `close` when dropped, also while a panic unwinds (else the scope
    /// would wait for ever for threads that wait for more tasks).
    pub fn close_on_drop(&self) -> CloseOnDrop<'scope> {
        CloseOnDrop(self.clone())
    }
}

/// See [`ScopedExecutor::close_on_drop`].
pub struct CloseOnDrop<'scope>(ScopedExecutor<'scope>);

impl Drop for CloseOnDrop<'_> {
    fn drop(&mut self) {
        self.0.close();
    }
}

/// Wakes a task: queues its id for the thread it runs on.
struct TaskWaker {
    thread: usize,
    id: usize,
    queued: AtomicBool,
    signal: Arc<Signal>,
}

impl Wake for TaskWaker {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        if !self.queued.swap(true, Ordering::SeqCst) {
            self.signal.state.lock().ready[self.thread].push_back(self.id);
            self.signal.changed.notify_all();
        }
    }
}

struct Slot<'scope> {
    task: LocalTask<'scope>,
    waker: Arc<TaskWaker>,
}

enum Next {
    Woken(usize),
    New,
    Exit,
}

fn run_worker(shared: &Shared<'_>, number: usize) {
    // The tasks await gRPC and timer futures, which need the remote runtime's context.
    let _runtime = crate::runtime::runtime().enter();
    let mut tasks: Vec<Option<Slot<'_>>> = Vec::new();
    // A panic that escaped a task (none do: `submit_async` catches them), rethrown once the
    // pool is done so that the scope reports it.
    let mut caught_panic = None;
    loop {
        let next = {
            let mut state = shared.signal.state.lock();
            loop {
                if let Some(id) = state.ready[number].pop_front() {
                    break Next::Woken(id);
                }
                if state.injected > 0 {
                    state.injected -= 1;
                    break Next::New;
                }
                if state.closed && state.live == 0 {
                    break Next::Exit;
                }
                state.idle += 1;
                shared.signal.changed.wait(&mut state);
                state.idle -= 1;
            }
        };
        let id = match next {
            Next::Exit => break,
            Next::Woken(id) => id,
            Next::New => {
                let start = shared
                    .inject
                    .lock()
                    .pop_front()
                    .expect("a counted task is queued");
                let id = tasks.iter().position(Option::is_none).unwrap_or_else(|| {
                    tasks.push(None);
                    tasks.len() - 1
                });
                let waker = Arc::new(TaskWaker {
                    thread: number,
                    id,
                    queued: AtomicBool::new(false),
                    signal: shared.signal.clone(),
                });
                tasks[id] = Some(Slot {
                    task: start(),
                    waker,
                });
                id
            }
        };
        // A wake-up for a task that finished (its slot is empty or reused) only polls again.
        let Some(slot) = tasks[id].as_mut() else {
            continue;
        };
        slot.waker.queued.store(false, Ordering::SeqCst);
        let waker = Waker::from(slot.waker.clone());
        let polled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            slot.task.as_mut().poll(&mut Context::from_waker(&waker))
        }));
        let done = match polled {
            Ok(Poll::Ready(())) => true,
            Ok(Poll::Pending) => false,
            Err(payload) => {
                caught_panic.get_or_insert(payload);
                true
            }
        };
        if done {
            tasks[id] = None;
            let mut state = shared.signal.state.lock();
            state.live -= 1;
            if state.live == 0 {
                drop(state);
                shared.signal.changed.notify_all();
            }
        }
    }
    if let Some(payload) = caught_panic {
        std::panic::resume_unwind(payload);
    }
}

/// The failure of a task that panicked: the panic's message (an unchecked exception thrown by
/// the callable).
#[derive(Debug)]
pub struct TaskPanic(pub String);

impl std::fmt::Display for TaskPanic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for TaskPanic {}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_else(|| "a task panicked".to_string())
}

/// How a cancel reaches a running task.
#[derive(Default)]
struct CancelState {
    cancelled: bool,
    /// The task's waker, so that a cancel wakes it to end.
    waker: Option<Waker>,
    /// The thread polling the task right now.
    running_on: Option<ThreadInterrupt>,
}

/// The future `submit_async` returns (Guava's `TrustedListenableFutureTask`).
struct TaskFuture<V> {
    base: AbstractFuture<V>,
    cancel_state: Mutex<CancelState>,
}

impl<V: Clone + Send + Sync + 'static> TaskFuture<V> {
    fn new() -> TaskFuture<V> {
        TaskFuture {
            base: AbstractFuture::new(),
            cancel_state: Mutex::new(CancelState::default()),
        }
    }
}

impl<V: Clone + Send + Sync + 'static> ListenableFuture<V> for TaskFuture<V> {
    fn cancel(&self, may_interrupt_if_running: bool) -> bool {
        let did_cancel = self.base.cancel(may_interrupt_if_running);
        if did_cancel {
            let waker = {
                let mut cancel_state = self.cancel_state.lock();
                cancel_state.cancelled = true;
                if may_interrupt_if_running && let Some(thread) = &cancel_state.running_on {
                    thread.interrupt();
                }
                cancel_state.waker.take()
            };
            if let Some(waker) = waker {
                waker.wake();
            }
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

type Callable<'scope, V> =
    Box<dyn FnOnce() -> LocalBoxFuture<'scope, Result<V, Cause>> + Send + 'scope>;

/// Runs one `submit_async` task: makes its future at the first poll (not at all if cancelled
/// before) and completes the `TaskFuture` with its outcome.
struct RunTask<'scope, V> {
    future: Arc<TaskFuture<V>>,
    callable: Option<Callable<'scope, V>>,
    running: Option<LocalBoxFuture<'scope, Result<V, Cause>>>,
}

impl<V: Clone + Send + Sync + 'static> Future for RunTask<'_, V> {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let this = &mut *self;
        {
            let mut cancel_state = this.future.cancel_state.lock();
            if cancel_state.cancelled {
                return Poll::Ready(());
            }
            cancel_state.waker = Some(cx.waker().clone());
            cancel_state.running_on = Some(ThreadInterrupt::current());
        }
        let polled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if this.running.is_none()
                && let Some(callable) = this.callable.take()
            {
                this.running = Some(callable());
            }
            this.running
                .as_mut()
                .expect("a task is polled after it was made")
                .as_mut()
                .poll(cx)
        }));
        {
            let mut cancel_state = this.future.cancel_state.lock();
            cancel_state.running_on = None;
            // An interrupt from a cancel is meant for this task only: the thread goes on with
            // others, so its status is cleared while no cancel can interrupt it.
            thread_interrupt::interrupted();
        }
        match polled {
            Ok(Poll::Pending) => Poll::Pending,
            Ok(Poll::Ready(Ok(value))) => {
                this.future.base.set(value);
                Poll::Ready(())
            }
            Ok(Poll::Ready(Err(cause))) => {
                this.future.base.set_exception(cause);
                Poll::Ready(())
            }
            Err(payload) => {
                this.future
                    .base
                    .set_exception(Arc::new(TaskPanic(panic_message(&*payload))));
                Poll::Ready(())
            }
        }
    }
}
