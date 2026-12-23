//! Tests of `util::scoped_executor` (the per-call MERKLE_TREE_BUILD_POOL) and of `Awaited`.
//!
//! PORT: no Java counterpart (the pinned tree has no Guava tests); these pin the
//! documented behaviour the port relies on: dropping an `Awaited` cancels with `true`,
//! `Futures.submitAsync`'s task is interrupted by `cancel(true)` and not run when cancelled
//! first, a task waiting for its children frees its thread, and a panic fails the future; also
//! that `setFuture` on a cancelled future cancels the future it is given.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::task::{Context, Poll};
use std::time::Duration;

use blaze_remote::util::listenable_future::{
    Awaited, Cause, FutureError, ListenableFuture, SettableFuture,
};
use blaze_remote::util::scoped_executor::{ScopedExecutor, TaskPanic};
use blaze_util::thread_interrupt;
use futures::future::LocalBoxFuture;

#[derive(Debug)]
struct TestException(&'static str);

impl std::fmt::Display for TestException {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for TestException {}

fn poll_once<V: Clone + Send + Sync + 'static>(
    awaited: &mut Awaited<V>,
) -> Poll<Result<V, FutureError>> {
    let waker = futures::task::noop_waker();
    std::pin::Pin::new(awaited).poll(&mut Context::from_waker(&waker))
}

use std::future::Future;

/// A future that records the `mayInterruptIfRunning` of every `cancel` and otherwise behaves as
/// the `SettableFuture` it wraps.
struct RecordingCancelFuture {
    inner: Arc<SettableFuture<i32>>,
    cancels: std::sync::Mutex<Vec<bool>>,
}

impl ListenableFuture<i32> for RecordingCancelFuture {
    fn cancel(&self, may_interrupt_if_running: bool) -> bool {
        self.cancels.lock().unwrap().push(may_interrupt_if_running);
        self.inner.cancel(may_interrupt_if_running)
    }
    fn add_listener(&self, listener: blaze_remote::util::listenable_future::Listener) {
        self.inner.add_listener(listener)
    }
    fn is_done(&self) -> bool {
        self.inner.is_done()
    }
    fn is_cancelled(&self) -> bool {
        self.inner.is_cancelled()
    }
    fn get(&self) -> Result<i32, FutureError> {
        self.inner.get()
    }
    fn outcome_if_done(&self) -> Option<Result<i32, FutureError>> {
        self.inner.outcome_if_done()
    }
}

fn recording_cancel_future() -> Arc<RecordingCancelFuture> {
    Arc::new(RecordingCancelFuture {
        inner: SettableFuture::create(),
        cancels: std::sync::Mutex::new(Vec::new()),
    })
}

#[test]
fn set_future_on_cancelled_future_cancels_supplied_future() {
    for may_interrupt_if_running in [false, true] {
        let future = SettableFuture::<i32>::create();
        assert!(future.cancel(may_interrupt_if_running));
        let supplied = recording_cancel_future();

        assert!(!future.set_future(supplied.clone() as Arc<dyn ListenableFuture<i32>>));

        assert!(supplied.is_cancelled());
        assert_eq!(
            *supplied.cancels.lock().unwrap(),
            vec![may_interrupt_if_running]
        );
        assert!(future.is_cancelled());
    }
}

#[test]
fn set_future_on_set_future_leaves_supplied_future_alone() {
    let future = SettableFuture::<i32>::create();
    let first = SettableFuture::<i32>::create();
    assert!(future.set_future(first.clone() as Arc<dyn ListenableFuture<i32>>));
    let second = recording_cancel_future();

    assert!(!future.set_future(second.clone() as Arc<dyn ListenableFuture<i32>>));

    assert!(!second.is_done());
    assert!(second.cancels.lock().unwrap().is_empty());
    first.set(7);
    assert_eq!(future.get().unwrap(), 7);
}

#[test]
fn awaited_dropped_before_done_cancels_future() {
    let future = SettableFuture::<i32>::create();
    let mut awaited = Awaited::new(future.clone() as Arc<dyn ListenableFuture<i32>>);
    assert!(poll_once(&mut awaited).is_pending());

    drop(awaited);

    assert!(future.is_cancelled());
}

#[test]
fn awaited_detached_leaves_future_running() {
    let future = SettableFuture::<i32>::create();
    let mut awaited = Awaited::new(future.clone() as Arc<dyn ListenableFuture<i32>>);
    assert!(poll_once(&mut awaited).is_pending());

    awaited.detach();
    drop(awaited);

    assert!(!future.is_done());
    assert!(future.set(1));
}

#[test]
fn awaited_completes_with_value() {
    let future = SettableFuture::<i32>::create();
    let mut awaited = Awaited::new(future.clone() as Arc<dyn ListenableFuture<i32>>);
    assert!(poll_once(&mut awaited).is_pending());
    future.set(7);

    assert!(matches!(poll_once(&mut awaited), Poll::Ready(Ok(7))));
    drop(awaited);
    assert!(!future.is_cancelled());
}

#[test]
fn submit_async_runs_task_on_named_thread() {
    let thread_name = std::sync::Mutex::new(None);
    let value = std::thread::scope(|scope| {
        let executor = ScopedExecutor::new(scope, 1, "test-pool-");
        let _closed = executor.close_on_drop();
        let future = executor.submit_async(|| -> LocalBoxFuture<'_, Result<i32, Cause>> {
            Box::pin(async {
                *thread_name.lock().unwrap() = std::thread::current().name().map(str::to_string);
                Ok(42)
            })
        });
        future.get()
    });
    assert!(matches!(value, Ok(42)));
    assert_eq!(thread_name.lock().unwrap().as_deref(), Some("test-pool-0"));
}

#[test]
fn submit_async_cancel_interrupts_running_thread() {
    let (started_tx, started) = mpsc::sync_channel(1);
    let interrupted = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let executor = ScopedExecutor::new(scope, 2, "test-pool-");
        let _closed = executor.close_on_drop();
        let future = executor.submit_async(|| -> LocalBoxFuture<'_, Result<i32, Cause>> {
            Box::pin(async {
                started_tx.send(()).unwrap();
                loop {
                    if thread_interrupt::interrupted() {
                        interrupted.store(true, Ordering::SeqCst);
                        return Err(Arc::new(TestException("interrupted")) as Cause);
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
            })
        });
        started.recv().unwrap();

        assert!(future.cancel(true));
        assert!(future.is_cancelled());
        // The scope ends once the interrupted task has ended.
    });
    assert!(interrupted.load(Ordering::SeqCst));
}

#[test]
fn submit_async_cancelled_before_start_never_runs() {
    let (release_tx, release) = mpsc::channel::<()>();
    let (started_tx, started) = mpsc::sync_channel(1);
    let second_ran = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let executor = ScopedExecutor::new(scope, 1, "test-pool-");
        let _closed = executor.close_on_drop();
        // The only thread is busy with the first task until it is released.
        let first = executor.submit_async(|| -> LocalBoxFuture<'_, Result<i32, Cause>> {
            Box::pin(async move {
                started_tx.send(()).unwrap();
                release.recv().unwrap();
                Ok(1)
            })
        });
        started.recv().unwrap();
        let second = executor.submit_async(|| -> LocalBoxFuture<'_, Result<i32, Cause>> {
            second_ran.store(true, Ordering::SeqCst);
            Box::pin(async { Ok(2) })
        });

        assert!(second.cancel(false));
        release_tx.send(()).unwrap();

        assert!(matches!(first.get(), Ok(1)));
        assert!(matches!(second.get(), Err(FutureError::Cancelled)));
    });
    assert!(!second_ran.load(Ordering::SeqCst));
}

#[test]
fn task_waiting_for_its_children_frees_its_thread() {
    let sum = std::thread::scope(|scope| {
        let executor = ScopedExecutor::new(scope, 1, "test-pool-");
        let _closed = executor.close_on_drop();
        let child_executor = executor.clone();
        let parent = executor.submit_async(move || -> LocalBoxFuture<'_, Result<i32, Cause>> {
            Box::pin(async move {
                let children: Vec<Awaited<i32>> = (0..3)
                    .map(|i| {
                        Awaited::new(child_executor.submit_async(
                            move || -> LocalBoxFuture<'_, Result<i32, Cause>> {
                                Box::pin(async move { Ok(i) })
                            },
                        ))
                    })
                    .collect();
                let mut sum = 0;
                for child in children {
                    sum += child.await.map_err(|e| Arc::new(e) as Cause)?;
                }
                Ok(sum)
            })
        });
        parent.get()
    });
    assert!(matches!(sum, Ok(3)));
}

#[test]
fn panic_in_task_fails_future_with_task_panic() {
    let outcome = std::thread::scope(|scope| {
        let executor = ScopedExecutor::new(scope, 1, "test-pool-");
        let _closed = executor.close_on_drop();
        let future = executor.submit_async(|| -> LocalBoxFuture<'_, Result<i32, Cause>> {
            Box::pin(async { panic!("task failed on purpose") })
        });
        future.get()
    });
    match outcome {
        Err(FutureError::Execution(cause)) => {
            let task_panic = cause.downcast_ref::<TaskPanic>().expect("a TaskPanic");
            assert_eq!(task_panic.0, "task failed on purpose");
        }
        other => panic!("expected a failure, got {other:?}"),
    }
}
