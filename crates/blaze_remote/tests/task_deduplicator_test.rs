//! Port of `com.google.devtools.build.lib.concurrent.TaskDeduplicatorTest`.
// Java test: src/test/java/com/google/devtools/build/lib/concurrent/TaskDeduplicatorTest.java

use std::collections::VecDeque;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use blaze_remote::util::listenable_future::{
    Cause, FutureError, ListenableFuture, SettableFuture, immediate_cancelled_future,
    immediate_future,
};
use blaze_remote::util::task_deduplicator::TaskDeduplicator;

#[allow(dead_code)]
#[path = "util/java_random.rs"]
mod java_random;

use java_random::JavaRandom;

// Executions in the tests that use attributes have an integer strength, as in MerkleTreeComputer:
// an execution started with a higher strength produces all that a weaker one does, so a caller
// may join an ongoing execution at least as strong as it needs, never a weaker one.
const WEAK: i32 = 0;
const STRONG: i32 = 1;

/// `JOIN_ANY`: tests without attributes accept any ongoing execution.
fn join_any<A>(_unused_attributes: &A) -> bool {
    true
}

/// `atLeast(strength)`.
fn at_least(strength: i32) -> impl Fn(&i32) -> bool {
    move |ongoing_strength| *ongoing_strength >= strength
}

/// `new IllegalStateException(message)` / `new RuntimeException(message)`.
#[derive(Debug)]
struct JavaException(&'static str, &'static str);

impl std::fmt::Display for JavaException {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.0, self.1)
    }
}

impl std::error::Error for JavaException {}

/// `isSameInstanceAs`.
fn same_instance(a: &Cause, b: &Cause) -> bool {
    std::ptr::addr_eq(Arc::as_ptr(a), Arc::as_ptr(b))
}

fn settable<V: Clone + Send + Sync + 'static>() -> Arc<SettableFuture<V>> {
    SettableFuture::create()
}

fn as_listenable<V: Clone + Send + Sync + 'static>(
    future: &Arc<SettableFuture<V>>,
) -> Arc<dyn ListenableFuture<V>> {
    future.clone()
}

/// A supplier that must not be called (`throw new IllegalStateException("should not be called")`).
fn should_not_be_called<V>() -> Arc<dyn ListenableFuture<V>> {
    panic!("IllegalStateException: should not be called")
}

#[test]
fn execute_task_finished_completed() {
    let deduplicator = TaskDeduplicator::<String, (), String>::new();
    let task_future = settable::<String>();

    let result = deduplicator.execute("key1".to_string(), (), join_any, || {
        as_listenable(&task_future)
    });

    task_future.set("value1".to_string());

    assert_eq!(result.get().unwrap(), "value1");
}

#[test]
fn execute_task_has_error_propagate_error() {
    let deduplicator = TaskDeduplicator::<String, (), String>::new();
    let task_future = settable::<String>();
    let error: Cause = Arc::new(JavaException("java.lang.IllegalStateException", "error"));

    let result = deduplicator.execute("key1".to_string(), (), join_any, || {
        as_listenable(&task_future)
    });

    task_future.set_exception(error.clone());

    match result.get() {
        Err(FutureError::Execution(cause)) => assert!(same_instance(&cause, &error)),
        other => panic!("expected ExecutionException, got {other:?}"),
    }
}

#[test]
fn execute_task_in_progress_no_re_execution() {
    let deduplicator = TaskDeduplicator::<String, (), String>::new();
    let task_future = settable::<String>();
    let execution_times = AtomicI32::new(0);

    let result1 = deduplicator.execute("key1".to_string(), (), join_any, || {
        execution_times.fetch_add(1, Ordering::SeqCst);
        as_listenable(&task_future)
    });

    // A second call with the same key gets the same execution, with no new one.
    let result2 = deduplicator.execute("key1".to_string(), (), join_any, should_not_be_called);

    assert!(!result1.is_done());
    assert!(!result2.is_done());

    task_future.set("value1".to_string());

    assert_eq!(result1.get().unwrap(), "value1");
    assert_eq!(result2.get().unwrap(), "value1");
    assert_eq!(execution_times.load(Ordering::SeqCst), 1);
}

#[test]
fn execute_task_finished_re_execution() {
    let deduplicator = TaskDeduplicator::<String, (), String>::new();
    let execution_times = AtomicI32::new(0);

    // First execution.
    let result1 = deduplicator.execute("key1".to_string(), (), join_any, || {
        execution_times.fetch_add(1, Ordering::SeqCst);
        let future = settable::<String>();
        future.set("value1".to_string());
        as_listenable(&future)
    });

    assert_eq!(result1.get().unwrap(), "value1");
    assert_eq!(execution_times.load(Ordering::SeqCst), 1);

    // A second call after the first finished runs the task again.
    let result2 = deduplicator.execute("key1".to_string(), (), join_any, || {
        execution_times.fetch_add(1, Ordering::SeqCst);
        let future = settable::<String>();
        future.set("value2".to_string());
        as_listenable(&future)
    });

    assert_eq!(result2.get().unwrap(), "value2");
    assert_eq!(execution_times.load(Ordering::SeqCst), 2);
}

#[test]
fn execute_task_canceled_re_execution() {
    let deduplicator = TaskDeduplicator::<String, (), String>::new();
    let execution_times = AtomicI32::new(0);

    // First execution.
    let result1 = deduplicator.execute("key1".to_string(), (), join_any, || {
        execution_times.fetch_add(1, Ordering::SeqCst);
        immediate_cancelled_future()
    });

    assert!(result1.is_cancelled());
    assert_eq!(execution_times.load(Ordering::SeqCst), 1);

    // A second call after the first finished runs the task again.
    let result2 = deduplicator.execute("key1".to_string(), (), join_any, || {
        execution_times.fetch_add(1, Ordering::SeqCst);
        immediate_cancelled_future()
    });

    assert!(result2.is_cancelled());
    assert_eq!(execution_times.load(Ordering::SeqCst), 2);
}

#[test]
fn execute_cancel_cancelled() {
    let deduplicator = TaskDeduplicator::<String, (), String>::new();
    let task_future = settable::<String>();

    let result = deduplicator.execute("key1".to_string(), (), join_any, || {
        as_listenable(&task_future)
    });

    result.cancel(true);

    assert!(result.is_cancelled());
    assert!(matches!(result.get(), Err(FutureError::Cancelled)));
}

#[test]
fn execute_cancel_when_multiple_futures_not_cancelled() {
    let deduplicator = TaskDeduplicator::<String, (), String>::new();
    let task_future = settable::<String>();

    let result1 = deduplicator.execute("key1".to_string(), (), join_any, || {
        as_listenable(&task_future)
    });
    let result2 = deduplicator.execute("key1".to_string(), (), join_any, || {
        as_listenable(&task_future)
    });

    // One future cancelled more than once.
    result1.cancel(true);
    result1.cancel(true);

    // The task still runs for the second future.
    assert!(result1.is_cancelled());
    assert!(!result2.is_done());

    task_future.set("value1".to_string());

    assert_eq!(result2.get().unwrap(), "value1");
}

#[test]
fn execute_cancel_when_multiple_futures_all_cancelled() {
    let deduplicator = TaskDeduplicator::<String, (), String>::new();
    let task_future = settable::<String>();

    let result1 = deduplicator.execute("key1".to_string(), (), join_any, || {
        as_listenable(&task_future)
    });
    let result2 = deduplicator.execute("key1".to_string(), (), join_any, || {
        as_listenable(&task_future)
    });

    // Both futures cancelled.
    result1.cancel(true);
    result2.cancel(true);

    assert!(result1.is_cancelled());
    assert!(result2.is_cancelled());
    assert!(task_future.is_cancelled());
}

#[test]
fn execute_multiple_tasks_complete_one() {
    let deduplicator = TaskDeduplicator::<String, (), String>::new();
    let task_future1 = settable::<String>();
    let task_future2 = settable::<String>();

    let result1 = deduplicator.execute("key1".to_string(), (), join_any, || {
        as_listenable(&task_future1)
    });
    let result2 = deduplicator.execute("key2".to_string(), (), join_any, || {
        as_listenable(&task_future2)
    });

    task_future1.set("value1".to_string());

    assert_eq!(result1.get().unwrap(), "value1");
    assert!(!result2.is_done());

    task_future2.set("value2".to_string());

    assert_eq!(result2.get().unwrap(), "value2");
}

#[test]
fn execute_error_in_async_callable_propagated() {
    let deduplicator = TaskDeduplicator::<String, (), String>::new();
    let expected_exception = Arc::new(JavaException(
        "java.lang.RuntimeException",
        "task creation failed",
    ));

    // PORT: the supplier's unchecked exception is a panic whose payload is the exception.
    let thrown = expected_exception.clone();
    let actual_exception = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        deduplicator.execute(
            "key1".to_string(),
            (),
            join_any,
            || -> Arc<dyn ListenableFuture<String>> { std::panic::panic_any(thrown) },
        )
    }))
    .err()
    .expect("execute should throw");
    let actual_exception = actual_exception
        .downcast::<Arc<JavaException>>()
        .expect("a RuntimeException");
    assert!(Arc::ptr_eq(&actual_exception, &expected_exception));
}

#[test]
fn execute_task_canceled_independently_all_callers_canceled() {
    let deduplicator = TaskDeduplicator::<String, (), String>::new();
    let task_future = settable::<String>();

    let result1 = deduplicator.execute("key1".to_string(), (), join_any, || {
        as_listenable(&task_future)
    });
    let result2 = deduplicator.execute("key1".to_string(), (), join_any, || {
        as_listenable(&task_future)
    });

    // The task is cancelled by whoever runs it, not by a caller (say its executor shut down).
    task_future.cancel(/* may_interrupt_if_running= */ true);

    assert!(result1.is_cancelled());
    assert!(result2.is_cancelled());
    assert!(matches!(result1.get(), Err(FutureError::Cancelled)));
}

#[test]
fn execute_cancel_one_future_other_still_sees_error() {
    let deduplicator = TaskDeduplicator::<String, (), String>::new();
    let task_future = settable::<String>();
    let error: Cause = Arc::new(JavaException("java.lang.IllegalStateException", "error"));

    let result1 = deduplicator.execute("key1".to_string(), (), join_any, || {
        as_listenable(&task_future)
    });
    let result2 = deduplicator.execute("key1".to_string(), (), join_any, || {
        as_listenable(&task_future)
    });

    result1.cancel(true);
    task_future.set_exception(error.clone());

    assert!(result1.is_cancelled());
    match result2.get() {
        Err(FutureError::Execution(cause)) => assert!(same_instance(&cause, &error)),
        other => panic!("expected ExecutionException, got {other:?}"),
    }
}

/// Cancelling a future releases exactly one reference to the shared task, also after the task
/// completed. A second release would otherwise show only in a rare race, where a concurrent
/// `execute` that finds the task just before it completes and retains it just after is refused
/// a good result and does the work again.
#[test]
fn execute_cancel_one_future_releases_exactly_one_reference() {
    let deduplicator = TaskDeduplicator::<String, (), String>::new();
    let task_future = settable::<String>();

    let result1 = deduplicator.execute("key1".to_string(), (), join_any, || {
        as_listenable(&task_future)
    });
    let result2 = deduplicator.execute("key1".to_string(), (), join_any, || {
        as_listenable(&task_future)
    });
    let result3 = deduplicator.execute("key1".to_string(), (), join_any, || {
        as_listenable(&task_future)
    });
    let shared_task = deduplicator
        .ongoing_execution_for_testing(&"key1".to_string())
        .unwrap();
    assert_eq!(shared_task.active_uses(), 3);

    result1.cancel(true);
    assert_eq!(shared_task.active_uses(), 2);

    task_future.set("value1".to_string());

    assert_eq!(result2.get().unwrap(), "value1");
    assert_eq!(result3.get().unwrap(), "value1");
    assert_eq!(shared_task.active_uses(), 2);
}

#[test]
fn execute_can_join_accepts_ongoing_execution_joins() {
    let deduplicator = TaskDeduplicator::<String, i32, String>::new();
    let task_future = settable::<String>();

    let result1 = deduplicator.execute("key1".to_string(), STRONG, at_least(STRONG), || {
        as_listenable(&task_future)
    });
    // The stronger ongoing execution satisfies a weaker caller.
    let result2 = deduplicator.execute(
        "key1".to_string(),
        WEAK,
        at_least(WEAK),
        should_not_be_called,
    );

    task_future.set("value1".to_string());

    assert_eq!(result1.get().unwrap(), "value1");
    assert_eq!(result2.get().unwrap(), "value1");
}

#[test]
fn execute_can_join_rejects_ongoing_execution_starts_new_execution() {
    let deduplicator = TaskDeduplicator::<String, i32, String>::new();
    let weak_task_future = settable::<String>();
    let strong_task_future = settable::<String>();
    let execution_times = AtomicI32::new(0);

    let weak_result = deduplicator.execute("key1".to_string(), WEAK, at_least(WEAK), || {
        execution_times.fetch_add(1, Ordering::SeqCst);
        as_listenable(&weak_task_future)
    });
    // The ongoing execution is too weak: this caller starts its own.
    let strong_result = deduplicator.execute("key1".to_string(), STRONG, at_least(STRONG), || {
        execution_times.fetch_add(1, Ordering::SeqCst);
        as_listenable(&strong_task_future)
    });

    assert_eq!(execution_times.load(Ordering::SeqCst), 2);

    // The replaced execution keeps running for the caller that joined it.
    strong_task_future.set("strong".to_string());
    assert_eq!(strong_result.get().unwrap(), "strong");
    assert!(!weak_result.is_done());

    weak_task_future.set("weak".to_string());
    assert_eq!(weak_result.get().unwrap(), "weak");
}

#[test]
fn execute_new_execution_takes_over_slot_later_callers_join_it() {
    let deduplicator = TaskDeduplicator::<String, i32, String>::new();
    let weak_task_future = settable::<String>();
    let strong_task_future = settable::<String>();

    let _unused = deduplicator.execute("key1".to_string(), WEAK, at_least(WEAK), || {
        as_listenable(&weak_task_future)
    });
    let strong_result = deduplicator.execute("key1".to_string(), STRONG, at_least(STRONG), || {
        as_listenable(&strong_task_future)
    });
    // The weak execution cannot be joined any more, the strong one that replaced it can.
    let late_weak_result = deduplicator.execute(
        "key1".to_string(),
        WEAK,
        at_least(WEAK),
        should_not_be_called,
    );

    strong_task_future.set("strong".to_string());

    assert_eq!(strong_result.get().unwrap(), "strong");
    assert_eq!(late_weak_result.get().unwrap(), "strong");
}

#[test]
fn execute_can_join_rejects_cancel_when_multiple_futures_not_cancelled() {
    let deduplicator = TaskDeduplicator::<String, i32, String>::new();
    let task_future = settable::<String>();

    let result1 = deduplicator.execute("key1".to_string(), STRONG, at_least(STRONG), || {
        as_listenable(&task_future)
    });
    let result2 = deduplicator.execute("key1".to_string(), WEAK, at_least(WEAK), || {
        as_listenable(&task_future)
    });

    result1.cancel(true);

    assert!(result1.is_cancelled());
    assert!(!result2.is_done());

    task_future.set("value1".to_string());

    assert_eq!(result2.get().unwrap(), "value1");
}

/// A caller never ends up on an execution its `can_join` rejects, not even one that a concurrent
/// call starts while it looks up the key. `MerkleTreeComputer`'s `KEEP_AND_REUPLOAD` relies on
/// this: joining a `KEEP` computation would skip the reupload of the blobs the cache lost.
#[test]
fn execute_concurrent_weaker_execution_never_joins_it() {
    let rounds = 2000;
    let failures = Arc::new(Mutex::new(Vec::<String>::new()));

    let test_executor_service = VirtualThreadPerTaskExecutor::new();
    for _round in 0..rounds {
        let deduplicator = Arc::new(TaskDeduplicator::<String, i32, i32>::new());
        let start = Arc::new(CountDownLatch::new(1));
        let done = Arc::new(CountDownLatch::new(2));

        {
            let (deduplicator, start, done, failures) = (
                deduplicator.clone(),
                start.clone(),
                done.clone(),
                failures.clone(),
            );
            test_executor_service.execute(move || {
                let outcome = catch_throwable(|| {
                    start.await_();
                    // Every execution completes with the strength it was started with.
                    let result =
                        deduplicator.execute("key1".to_string(), STRONG, at_least(STRONG), || {
                            immediate_future(STRONG)
                        });
                    match result.get() {
                        Ok(strength) if strength != STRONG => {
                            Err(format!("joined an execution of strength {strength}"))
                        }
                        Ok(_) => Ok(()),
                        Err(e) => Err(e.to_string()),
                    }
                });
                if let Err(failure) = outcome {
                    failures.lock().unwrap().push(failure);
                }
                done.count_down();
            });
        }
        {
            let (deduplicator, start, done, failures) = (
                deduplicator.clone(),
                start.clone(),
                done.clone(),
                failures.clone(),
            );
            test_executor_service.execute(move || {
                let outcome = catch_throwable(|| {
                    start.await_();
                    let task_future = settable::<i32>();
                    let result =
                        deduplicator.execute("key1".to_string(), WEAK, at_least(WEAK), || {
                            as_listenable(&task_future)
                        });
                    // The execution stays in flight a moment, overlapping the stronger call.
                    task_future.set(WEAK);
                    result.get().map(|_unused| ()).map_err(|e| e.to_string())
                });
                if let Err(failure) = outcome {
                    failures.lock().unwrap().push(failure);
                }
                done.count_down();
            });
        }

        start.count_down();
        done.await_();
    }
    test_executor_service.close();

    assert_eq!(*failures.lock().unwrap(), Vec::<String>::new());
}

#[test]
fn execute_execute_and_cancel_loop_no_errors() {
    let task_count = 1000;
    let max_key = 20;
    let random = Arc::new(Mutex::new(unseeded_random()));
    let math_random = Arc::new(Mutex::new(unseeded_random()));
    let deduplicator = Arc::new(TaskDeduplicator::<String, (), ()>::new());
    let throwables = Arc::new(Mutex::new(Vec::<String>::new()));

    let task_executor_service = Arc::new(FixedThreadPool::new(50));
    let test_executor_service = VirtualThreadPerTaskExecutor::new();
    for _i in 0..task_count {
        let (random, math_random, deduplicator, throwables, task_executor_service) = (
            random.clone(),
            math_random.clone(),
            deduplicator.clone(),
            throwables.clone(),
            task_executor_service.clone(),
        );
        test_executor_service.execute(move || {
            let outcome = catch_throwable(|| {
                let key = format!("key{}", random.lock().unwrap().next_int(max_key));
                let future = deduplicator.execute(key, (), join_any, || {
                    submit(
                        move || {
                            // `Thread.sleep((long) (Math.random() * 100))`.
                            let millis = math_random.lock().unwrap().next_int(100);
                            std::thread::sleep(Duration::from_millis(millis as u64));
                            Ok(())
                        },
                        &task_executor_service,
                    )
                });

                if !future.is_done() && random.lock().unwrap().next_boolean() {
                    future.cancel(true);
                    Ok(())
                } else {
                    future.get().map_err(|e| e.to_string())
                }
            });
            if let Err(throwable) = outcome {
                throwables.lock().unwrap().push(throwable);
            }
        });
    }
    test_executor_service.close();
    task_executor_service.close();

    let throwables = throwables.lock().unwrap();
    assert!(throwables.is_empty(), "{throwables:#?}");
}

#[test]
fn mixed_operations_execute_and_cancel_loop_no_errors() {
    let task_count = 20000;
    let max_key = 20;
    let random = Arc::new(Mutex::new(unseeded_random()));
    let deduplicator = Arc::new(TaskDeduplicator::<String, i32, i32>::new());
    let throwables = Arc::new(Mutex::new(Vec::<String>::new()));

    let task_executor_service = Arc::new(FixedThreadPool::new(8));
    let test_executor_service = VirtualThreadPerTaskExecutor::new();
    for _i in 0..task_count {
        let (random, deduplicator, throwables, task_executor_service) = (
            random.clone(),
            deduplicator.clone(),
            throwables.clone(),
            task_executor_service.clone(),
        );
        test_executor_service.execute(move || {
            let outcome = catch_throwable(|| {
                let key = format!("key{}", random.lock().unwrap().next_int(max_key));
                let strength = random.lock().unwrap().next_int(3);
                let future = deduplicator.execute(key, strength, at_least(strength), || {
                    submit(
                        move || {
                            // `Thread.sleep(0, 200_000)`.
                            std::thread::sleep(Duration::from_nanos(200_000));
                            Ok(strength)
                        },
                        &task_executor_service,
                    )
                });
                if !future.is_done() && random.lock().unwrap().next_boolean() {
                    future.cancel(true);
                    Ok(())
                } else {
                    // A joined execution never has less strength than this caller asked for.
                    match future.get() {
                        Ok(value) if value >= strength => Ok(()),
                        Ok(value) => Err(format!(
                            "expected to be at least: {strength}\nbut was: {value}"
                        )),
                        Err(e) => Err(e.to_string()),
                    }
                }
            });
            if let Err(throwable) = outcome {
                throwables.lock().unwrap().push(throwable);
            }
        });
    }
    test_executor_service.close();
    task_executor_service.close();

    let throwables = throwables.lock().unwrap();
    assert!(throwables.is_empty(), "{throwables:#?}");
}

// ---------------------------------------------------------------------------------------------
// What the JDK and Guava give the Java test.

/// Runs `body`, turning a panic into the failure it carries (`catch (Throwable e)`).
fn catch_throwable(body: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(body)) {
        Ok(outcome) => outcome,
        Err(payload) => Err(payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap_or_else(|| "a panic".to_string())),
    }
}

/// `new Random()`: an unseeded generator.
///
/// PORT: Java seeds it from a uniquifier and `System.nanoTime()`; here from the clock. The tests
/// only need values that differ between runs. `Math.random() * 100` cast to `long` is
/// `nextInt(100)` of a second such generator.
fn unseeded_random() -> JavaRandom {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    JavaRandom::new(nanos as i64)
}

/// `Futures.submit(callable, executor)`: a future for `callable`, run on `executor` unless the
/// future was cancelled first.
///
/// PORT: Guava's `TrustedListenableFutureTask`, behaviour from its documented contract. Its
/// `cancel(true)` interrupts the callable's thread; a Rust thread cannot be
/// interrupted, so the callable runs to its end and its result is dropped.
fn submit<V: Clone + Send + Sync + 'static>(
    callable: impl FnOnce() -> Result<V, Cause> + Send + 'static,
    executor: &FixedThreadPool,
) -> Arc<dyn ListenableFuture<V>> {
    let future = settable::<V>();
    let task = future.clone();
    executor.execute(move || {
        if task.is_done() {
            return;
        }
        match callable() {
            Ok(value) => {
                task.set(value);
            }
            Err(cause) => {
                task.set_exception(cause);
            }
        }
    });
    future
}

type Task = Box<dyn FnOnce() + Send + 'static>;

/// `Executors.newFixedThreadPool(n)`; `close()` is `shutdown()` and waiting for the threads.
struct FixedThreadPool {
    sender: Mutex<Option<mpsc::Sender<Task>>>,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

impl FixedThreadPool {
    fn new(n_threads: usize) -> FixedThreadPool {
        let (sender, receiver) = mpsc::channel::<Task>();
        let receiver = Arc::new(Mutex::new(receiver));
        let threads = (0..n_threads)
            .map(|_| {
                let receiver = receiver.clone();
                std::thread::spawn(move || {
                    loop {
                        let task = receiver.lock().unwrap().recv();
                        match task {
                            Ok(task) => task(),
                            Err(_) => return,
                        }
                    }
                })
            })
            .collect();
        FixedThreadPool {
            sender: Mutex::new(Some(sender)),
            threads: Mutex::new(threads),
        }
    }

    fn execute(&self, task: impl FnOnce() + Send + 'static) {
        self.sender
            .lock()
            .unwrap()
            .as_ref()
            .expect("RejectedExecutionException")
            .send(Box::new(task))
            .expect("RejectedExecutionException");
    }

    fn close(&self) {
        self.sender.lock().unwrap().take();
        for thread in std::mem::take(&mut *self.threads.lock().unwrap()) {
            thread.join().unwrap();
        }
    }
}

/// `Executors.newVirtualThreadPerTaskExecutor()`; `close()` waits for every task.
///
/// PORT: a virtual thread is cheap and an OS thread is not, so at most `MAX_LIVE_THREADS`
/// threads run at once here and `execute` waits for one to end when that many are alive.
struct VirtualThreadPerTaskExecutor {
    live: Arc<(Mutex<usize>, Condvar)>,
    threads: Mutex<VecDeque<JoinHandle<()>>>,
}

impl VirtualThreadPerTaskExecutor {
    const MAX_LIVE_THREADS: usize = 256;

    fn new() -> VirtualThreadPerTaskExecutor {
        VirtualThreadPerTaskExecutor {
            live: Arc::new((Mutex::new(0), Condvar::new())),
            threads: Mutex::new(VecDeque::new()),
        }
    }

    fn execute(&self, task: impl FnOnce() + Send + 'static) {
        {
            let (count, changed) = &*self.live;
            let mut count = count.lock().unwrap();
            while *count >= Self::MAX_LIVE_THREADS {
                count = changed.wait(count).unwrap();
            }
            *count += 1;
        }
        let live = self.live.clone();
        let handle = std::thread::spawn(move || {
            task();
            let (count, changed) = &*live;
            *count.lock().unwrap() -= 1;
            changed.notify_all();
        });
        let mut threads = self.threads.lock().unwrap();
        threads.push_back(handle);
        // Join the threads that ended, so that the list stays short.
        while threads.front().is_some_and(|t| t.is_finished()) {
            threads.pop_front().unwrap().join().unwrap();
        }
    }

    fn close(&self) {
        for thread in std::mem::take(&mut *self.threads.lock().unwrap()) {
            thread.join().unwrap();
        }
    }
}

/// `java.util.concurrent.CountDownLatch`.
struct CountDownLatch {
    count: Mutex<usize>,
    zero: Condvar,
}

impl CountDownLatch {
    fn new(count: usize) -> CountDownLatch {
        CountDownLatch {
            count: Mutex::new(count),
            zero: Condvar::new(),
        }
    }

    fn count_down(&self) {
        let mut count = self.count.lock().unwrap();
        if *count > 0 {
            *count -= 1;
            if *count == 0 {
                self.zero.notify_all();
            }
        }
    }

    fn await_(&self) {
        let mut count = self.count.lock().unwrap();
        while *count > 0 {
            count = self.zero.wait(count).unwrap();
        }
    }
}
