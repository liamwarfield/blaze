//! `AbstractQueueVisitor`: a [`QuiescingExecutor`] that wraps an [`ExecutorService`].
// Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:45 AbstractQueueVisitor

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::thread::ThreadId;
use std::time::Duration;

use parking_lot::{Mutex, RwLock};

use super::blocking_stack::BlockingStack;
use super::count_down_latch::CountDownLatch;
use super::error_classifier::{ErrorClassification, ErrorClassifier};
use super::executor::{Executor, ExecutorService, RejectedExecutionException, Runnable};
use super::fork_join_quiescing_executor::ForkJoinQuiescingExecutor;
use super::interruptible_wait::Monitor;
use super::listenable_future::ListenableFuture;
use super::named_fork_join_pool::new_named_pool;
use super::quiescing_executor::QuiescingExecutor;
use super::thread_pool_executor::{NameFormatThreadFactory, ThreadPoolExecutor};
use super::throwable::Throwable;
use crate::check_state;
use crate::thread_interrupt::{self, InterruptedException, ThreadInterrupt};

/// What a hand-off's caller does when the executor refuses the runnable it hands on (see
/// [`with_refusal_hook`]).
pub type RefusalHook = Box<dyn FnOnce() + Send>;

thread_local! {
    /// The hook of the hand-off this thread is about to make ([`with_refusal_hook`]).
    static REFUSAL_HOOK: RefCell<Option<RefusalHook>> = const { RefCell::new(None) };
}

/// Runs `f` with `hook` as the refusal hook of the next hand-off this thread makes: the first
/// [`AbstractQueueVisitor::execute_with_executor_service`] inside `f` takes the hook on entry
/// (so a hand-off nested in it, as under a caller-runs policy, does not see it) and calls it only
/// when the executor refused the runnable (the branch of `recordError`, after it). A stallable
/// runnable that the multi-executor visitor holds until the go-ahead keeps the hook with it for
/// its launch. A hook that no hand-off took is dropped when `f` returns.
///
/// PORT: no Java counterpart (blocking engine, deleted in stage 7). Java's visitor takes a
/// refused runnable off its own count only (AbstractQueueVisitor.java:393); Blaze's Skyframe
/// engine also counts its tasks, and the hook is how it learns that one of them will never run.
pub fn with_refusal_hook<R>(hook: RefusalHook, f: impl FnOnce() -> R) -> R {
    /// Puts the slot back as it was, also when `f` unwinds; a hook left unused is dropped.
    struct Restore(Option<RefusalHook>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let previous = self.0.take();
            let _unused =
                REFUSAL_HOOK.with(|slot| std::mem::replace(&mut *slot.borrow_mut(), previous));
        }
    }
    let previous = REFUSAL_HOOK.with(|slot| slot.borrow_mut().replace(hook));
    let _restore = Restore(previous);
    f()
}

/// Takes this thread's refusal hook, if [`with_refusal_hook`] set one that no hand-off took.
pub(crate) fn take_refusal_hook() -> Option<RefusalHook> {
    REFUSAL_HOOK.with(|slot| slot.borrow_mut().take())
}

/// The Java class name, for the logger.
const CLASS_NAME: &str = "com.google.devtools.build.lib.concurrent.AbstractQueueVisitor";

/// Whether an [`AbstractQueueVisitor`] will own the [`ExecutorService`] it is running tasks on.
// Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:222 AbstractQueueVisitor.ExecutorOwnership
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExecutorOwnership {
    /// Shut down the executor once the visitation is done (after `awaitQuiescence`).
    ///
    /// Callers must not shut down the executor service while queue visitors use it.
    Private,
    /// Keep the executor running after the visitation is done.
    Shared,
}

/// What to do if a task throws an uncaught exception.
// Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:235 AbstractQueueVisitor.ExceptionHandlingMode
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExceptionHandlingMode {
    /// Don't run new tasks after one throws an uncaught exception.
    FailFast,
    /// Keep running new tasks when one throws an uncaught exception.
    KeepGoing,
}

/// A throwable the visitor keeps (`unhandled`, `catastrophe`): Java keeps the object in both
/// fields when `recordError` saves it, never clears them, and throws the same object at every
/// later wait that reads them (AbstractQueueVisitor.java:264-265, :288-290, :586, :611). PORT: a
/// panic payload can be thrown only once (`resume_unwind` moves it), so the two fields share it,
/// with its classification taken when it was caught (`classify` depends only on the throwable),
/// and each throw is a copy of it where the payload can be copied ([`Throwable::try_clone`]).
struct Saved {
    throwable: Mutex<Option<Throwable>>,
    classification: ErrorClassification,
}

impl Saved {
    fn new(throwable: Throwable, classification: ErrorClassification) -> Arc<Saved> {
        Arc::new(Saved {
            throwable: Mutex::new(Some(throwable)),
            classification,
        })
    }

    /// `Throwables.propagateIfPossible(t)` / `throwIfUnchecked(t)`: every throwable of a task is
    /// unchecked, so it is thrown. The field keeps it for the next wait.
    fn rethrow(&self) -> ! {
        let mut held = self.throwable.lock();
        let throwable = match held.as_ref().and_then(Throwable::try_clone) {
            Some(copy) => copy,
            // A payload that cannot be copied is thrown itself, so only once.
            None => match held.take() {
                Some(t) => t,
                // Not reached: a throwable is kept only when a task's throw is classified
                // critical, and every classifier that can do that at the pin
                // (ErrorClassifier.java:43-49, :64-69; ParallelEvaluatorErrorClassifier.java:30-41;
                // InvalidatingNodeVisitor.java:79-87; AbstractShardedVisitor.java:38-46;
                // LegacyIncludeScanner.java:654-667; ParallelVisitor.java:107-120) gets, in Blaze,
                // only payloads that `Throwable::try_clone` copies: a `JavaError`
                // (thread_pool_executor.rs:242, fork_join_pool.rs:569), a
                // `RejectedExecutionException` (thread_pool_executor.rs:218,
                // fork_join_pool.rs:866), or a panic message (`String`, `&'static str`). A port
                // that adds a classifier, or a typed panic payload that can reach a visitor,
                // reopens this line: copy the payload in `try_clone`, or port the second throw.
                // The include scanner's visitor (blaze_rules legacy_include_scanner.rs) keeps
                // payloads that cannot be copied (its three wrappers of a task's checked
                // exception, which it classifies as not critical) and does not wait on the
                // visitor again after one was thrown (`IncludeVisitor::process_internal`).
                None => unreachable!(
                    "AbstractQueueVisitor: a kept throwable that cannot be copied was thrown a \
                     second time"
                ),
            },
        };
        drop(held);
        throwable.rethrow()
    }
}

/// The methods a subclass of `AbstractQueueVisitor` overrides (Java's `protected` methods).
/// Each default is the base class's method.
pub trait QueueVisitorHooks: Send + Sync + 'static {
    /// `executeWrappedRunnable(runnable, executorService)`.
    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:343 AbstractQueueVisitor.executeWrappedRunnable
    fn execute_wrapped_runnable(
        &self,
        runnable: WrappedRunnable,
        executor_service: &Arc<dyn ExecutorService>,
    ) {
        executor_service.execute(Box::new(move || runnable.run()));
    }

    /// `blockNewActions()`.
    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:489 AbstractQueueVisitor.blockNewActions
    fn block_new_actions(&self, visitor: &AbstractQueueVisitor) -> bool {
        visitor.default_block_new_actions()
    }

    /// `shutdownExecutorService(catastrophe)`.
    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:630 AbstractQueueVisitor.shutdownExecutorService
    fn shutdown_executor_service(&self, visitor: &AbstractQueueVisitor) {
        visitor.default_shutdown_executor_service();
    }
}

/// The base class's methods, for a visitor without a subclass.
struct BaseHooks;

impl QueueVisitorHooks for BaseHooks {}

struct Core {
    /// The most severe unhandled exception thrown by a worker thread, according to
    /// `error_classifier`. This exception gets propagated to the calling thread of
    /// `awaitQuiescence`. We use the most severe error for the sake of not masking e.g. crashes
    /// in worker threads after the first critical error that can occur due to race conditions in
    /// client code.
    ///
    /// The lock is Java's `synchronized` of `maybeSaveUnhandledThrowable`.
    unhandled: Mutex<Option<Arc<Saved>>>,
    /// `unhandled != null`, readable without the lock (Java's field is `volatile`).
    has_unhandled: AtomicBool,
    /// An uncaught exception when submitting a job to the executor service is catastrophic, and
    /// usually indicates a lack of stack space on which to allocate a native thread. The service
    /// may reach an inconsistent state in such circumstances, so we avoid blocking on its
    /// termination when this field is set.
    catastrophe: Mutex<Option<Arc<Saved>>>,
    /// `zeroRemainingTasksLock` with `zeroRemainingTasksCondition`, the condition
    /// `remainingTasks.get() == 0 || jobsMustBeStopped`.
    zero_remaining_tasks: Arc<Monitor<()>>,
    /// The number of runnables `execute`-d that have not finished evaluation.
    remaining_tasks: AtomicI64,
    /// A thread that wants to add or remove a future from `outstanding_futures` must first
    /// obtain the read lock and then check `thread_interrupted`. The thread that cancels all
    /// futures must first set `thread_interrupted`, and then obtain the write lock.
    ///
    /// PORT: Java's `ReentrantReadWriteLock` lets a reader read again (a listener that runs at
    /// once inside `dependOnFuture`); the reads here are `read_recursive`.
    outstanding_futures_lock: RwLock<()>,
    /// By the future's address (Java's set of futures, by identity).
    outstanding_futures: Mutex<HashMap<usize, Arc<dyn ListenableFuture>>>,
    /// Flag used to record when all threads were killed by failed action execution. Only ever
    /// transitions from false to true.
    jobs_must_be_stopped: AtomicBool,
    /// Map from thread to number of jobs executing in the thread. Used for interrupt handling.
    jobs: Mutex<HashMap<ThreadId, (ThreadInterrupt, u64)>>,
    executor_service: Arc<dyn ExecutorService>,
    /// Flag used to record when the main thread (the thread which called `awaitQuiescence`) is
    /// interrupted.
    ///
    /// When this is true, adding tasks to the executor service will fail quietly as a part of
    /// the process of shutting down the worker threads.
    thread_interrupted: AtomicBool,
    /// Latches used to signal when the visitor has been interrupted or seen an exception. Used
    /// only for testing.
    interrupted_latch: Arc<CountDownLatch>,
    exception_latch: Arc<CountDownLatch>,
    /// If `FailFast`, don't run new actions after an uncaught exception.
    exception_handling_mode: ExceptionHandlingMode,
    /// If `Private`, shut down the executor service on completion.
    executor_ownership: ExecutorOwnership,
    error_classifier: Arc<dyn ErrorClassifier>,
    hooks: Box<dyn QueueVisitorHooks>,
}

/// A [`QuiescingExecutor`] implementation that wraps an [`ExecutorService`].
///
/// PORT: a handle; clones share the visitor (its tasks hold one on the worker threads).
// Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:45 AbstractQueueVisitor
#[derive(Clone)]
pub struct AbstractQueueVisitor {
    core: Arc<Core>,
}

/// A wrapped runnable that:
///
/// - records that it ran,
/// - records the thread running it in the visitor's jobs while it runs,
/// - does not run the original runnable if `blockNewActions` returns true,
/// - synchronously runs the original runnable,
/// - catches any throwable it throws, and if it is the most severe throwable seen by the
///   visitor, keeps it as `unhandled`, and sets `jobsMustBeStopped` if necessary,
/// - and, lastly, decrements the remaining tasks.
// Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:412 AbstractQueueVisitor.WrappedRunnable
pub struct WrappedRunnable {
    visitor: AbstractQueueVisitor,
    original_runnable: Runnable,
    ran: Arc<AtomicBool>,
}

// PORT: skipped, unused at the pin (no executor orders its queue by its runnables): AbstractQueueVisitor.WrappedRunnable.compareTo

impl WrappedRunnable {
    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:421 AbstractQueueVisitor.WrappedRunnable.run
    pub fn run(self) {
        let WrappedRunnable {
            visitor,
            original_runnable,
            ran,
        } = self;
        ran.store(true, Ordering::SeqCst);
        let thread = std::thread::current().id();
        visitor.add_job(thread);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if visitor.core.hooks.block_new_actions(&visitor) {
                // Make any newly enqueued tasks quickly die. We check after adding to the jobs
                // map so that if another thread is racing to kill this thread and didn't make it
                // before this conditional, it will be able to find and kill this thread anyway.
                return;
            }
            original_runnable();
        }));
        if let Err(payload) = result {
            visitor.maybe_save_unhandled_throwable(Throwable::from_panic(payload), true);
        }
        visitor.remove_job(thread);
        visitor.decrement_remaining_tasks();
    }
}

impl AbstractQueueVisitor {
    /// The default function for constructing thread pools: a fixed-size `ThreadPoolExecutor`
    /// whose threads are named `<poolName> <n>`.
    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:147 AbstractQueueVisitor.createExecutorService
    fn create_thread_pool_executor(
        parallelism: usize,
        keep_alive_time: Duration,
        work_queue: Box<dyn super::blocking_queue::BlockingQueue<Runnable>>,
        pool_name: &str,
    ) -> Arc<dyn ExecutorService> {
        Arc::new(ThreadPoolExecutor::with_thread_factory(
            parallelism,
            parallelism,
            keep_alive_time,
            work_queue,
            Box::new(NameFormatThreadFactory::new(format!("{pool_name} %d"))),
        ))
    }

    /// A fork-join pool of `parallelism` threads named `<pool_name>-<n>`.
    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:165 AbstractQueueVisitor.createExecutorService
    pub fn create_executor_service(
        parallelism: usize,
        pool_name: &str,
    ) -> Arc<dyn ExecutorService> {
        new_named_pool(pool_name, parallelism)
    }

    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:169 AbstractQueueVisitor.createWithExecutorService
    pub fn create_with_executor_service(
        executor_service: Arc<dyn ExecutorService>,
        exception_handling_mode: ExceptionHandlingMode,
        error_classifier: Arc<dyn ErrorClassifier>,
    ) -> AbstractQueueVisitor {
        if executor_service.is_fork_join_pool() {
            return ForkJoinQuiescingExecutor::new_builder()
                .with_ownership_of_service(executor_service)
                .set_error_classifier(error_classifier)
                .build()
                .into();
        }
        AbstractQueueVisitor::with_executor_service(
            executor_service,
            ExecutorOwnership::Private,
            exception_handling_mode,
            error_classifier,
        )
    }

    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:183 AbstractQueueVisitor.create
    pub fn create(
        name: &str,
        parallelism: usize,
        error_classifier: Arc<dyn ErrorClassifier>,
    ) -> AbstractQueueVisitor {
        AbstractQueueVisitor::create_with_executor_service(
            new_named_pool(name, parallelism),
            ExceptionHandlingMode::KeepGoing, // Not actually used.
            error_classifier,
        )
    }

    /// Create the visitor on a new thread pool of `parallelism` threads named
    /// `<pool_name> <n>`, with a last-in, first-out queue ([`BlockingStack`]), which it owns.
    ///
    /// `keep_alive_time`: the keep-alive time for the executor service, if applicable.
    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:204 AbstractQueueVisitor.<init>
    pub fn new(
        parallelism: usize,
        keep_alive_time: Duration,
        exception_handling_mode: ExceptionHandlingMode,
        pool_name: &str,
        error_classifier: Arc<dyn ErrorClassifier>,
    ) -> AbstractQueueVisitor {
        AbstractQueueVisitor::with_executor_service(
            AbstractQueueVisitor::create_thread_pool_executor(
                parallelism,
                keep_alive_time,
                Box::new(BlockingStack::new()),
                pool_name,
            ),
            ExecutorOwnership::Private,
            exception_handling_mode,
            error_classifier,
        )
    }

    /// Create the visitor on `executor_service`.
    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:251 AbstractQueueVisitor.<init>
    pub fn with_executor_service(
        executor_service: Arc<dyn ExecutorService>,
        executor_ownership: ExecutorOwnership,
        exception_handling_mode: ExceptionHandlingMode,
        error_classifier: Arc<dyn ErrorClassifier>,
    ) -> AbstractQueueVisitor {
        AbstractQueueVisitor::with_hooks(
            executor_service,
            executor_ownership,
            exception_handling_mode,
            error_classifier,
            Box::new(BaseHooks),
        )
    }

    /// The constructor of a subclass: `hooks` are the methods it overrides.
    pub fn with_hooks(
        executor_service: Arc<dyn ExecutorService>,
        executor_ownership: ExecutorOwnership,
        exception_handling_mode: ExceptionHandlingMode,
        error_classifier: Arc<dyn ErrorClassifier>,
        hooks: Box<dyn QueueVisitorHooks>,
    ) -> AbstractQueueVisitor {
        AbstractQueueVisitor {
            core: Arc::new(Core {
                unhandled: Mutex::new(None),
                has_unhandled: AtomicBool::new(false),
                catastrophe: Mutex::new(None),
                zero_remaining_tasks: Monitor::new(()),
                remaining_tasks: AtomicI64::new(0),
                outstanding_futures_lock: RwLock::new(()),
                outstanding_futures: Mutex::new(HashMap::new()),
                jobs_must_be_stopped: AtomicBool::new(false),
                jobs: Mutex::new(HashMap::new()),
                executor_service,
                thread_interrupted: AtomicBool::new(false),
                interrupted_latch: Arc::new(CountDownLatch::new(1)),
                exception_latch: Arc::new(CountDownLatch::new(1)),
                exception_handling_mode,
                executor_ownership,
                error_classifier,
                hooks,
            }),
        }
    }

    fn catastrophe(&self) -> Option<Arc<Saved>> {
        self.core.catastrophe.lock().clone()
    }

    /// `if (catastrophe != null) Throwables.throwIfUnchecked(catastrophe)` in a subclass's
    /// `shutdownExecutorService(catastrophe)`: throws the visitor's catastrophe, if it has one.
    pub(crate) fn rethrow_catastrophe_if_any(&self) {
        if let Some(catastrophe) = self.catastrophe() {
            catastrophe.rethrow();
        }
    }

    fn remaining_or_stopped(&self) -> bool {
        self.core.remaining_tasks.load(Ordering::SeqCst) != 0
            && !self.core.jobs_must_be_stopped.load(Ordering::SeqCst)
    }

    /// Schedules a runnable to be executed in a worker thread on `executor_service`.
    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:321 AbstractQueueVisitor.executeWithExecutorService
    pub fn execute_with_executor_service(
        &self,
        runnable: Runnable,
        executor_service: &Arc<dyn ExecutorService>,
    ) {
        // PORT: the refusal hook of this hand-off (see `with_refusal_hook`), taken on entry so
        // that a hand-off nested in this one does not see it.
        let refusal_hook = take_refusal_hook();
        let ran = Arc::new(AtomicBool::new(false));
        let wrapped_runnable = WrappedRunnable {
            visitor: self.clone(),
            original_runnable: runnable,
            ran: Arc::clone(&ran),
        };
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // It's impossible for this increment to result in remainingTasks.get <= 0 because
            // remainingTasks is never negative. Therefore it isn't necessary to check its value
            // for the purpose of updating zeroRemainingTasks.
            let tasks = self.core.remaining_tasks.fetch_add(1, Ordering::SeqCst) + 1;
            check_state!(
                tasks > 0,
                "Incrementing remaining tasks counter resulted in impossible non-positive number."
            );
            self.core
                .hooks
                .execute_wrapped_runnable(wrapped_runnable, executor_service);
        }));
        if let Err(payload) = result
            && !ran.load(Ordering::SeqCst)
        {
            // Note that keeping track of ranTask is necessary to disambiguate the case where
            // execute() itself failed, vs. a caller-runs policy on pool exhaustion, where the
            // runnable threw.
            self.record_error(Throwable::from_panic(payload));
            // PORT: the caller learns that its runnable will not run (see `with_refusal_hook`).
            if let Some(hook) = refusal_hook {
                hook();
            }
        }
    }

    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:347 AbstractQueueVisitor.maybeSaveUnhandledThrowable
    fn maybe_save_unhandled_throwable(&self, e: Throwable, mark_to_stop_jobs: bool) {
        let classification = self.core.error_classifier.classify(&e);
        self.save_unhandled(Saved::new(e, classification), mark_to_stop_jobs);
    }

    fn save_unhandled(&self, e: Arc<Saved>, mark_to_stop_jobs: bool) {
        let mut unhandled = self.core.unhandled.lock();
        let mut critical = false;
        let error_classification = e.classification;
        match error_classification {
            ErrorClassification::AsCriticalAsPossible | ErrorClassification::CriticalAndLog => {
                critical = true;
                let cause = e
                    .throwable
                    .lock()
                    .as_ref()
                    .map(Throwable::message)
                    .unwrap_or_default();
                crate::server_logger::warning(
                    CLASS_NAME,
                    "maybeSaveUnhandledThrowable",
                    "Found critical error in queue visitor",
                    Some(&cause),
                );
            }
            ErrorClassification::Critical => critical = true,
            _ => {}
        }
        if unhandled
            .as_ref()
            .is_none_or(|u| error_classification > u.classification)
        {
            // Save the most severe error.
            *unhandled = Some(Arc::clone(&e));
            self.core.has_unhandled.store(true, Ordering::SeqCst);
            self.core.exception_latch.count_down();
        }
        if mark_to_stop_jobs {
            let _g = self.core.zero_remaining_tasks.lock();
            if critical && !self.core.jobs_must_be_stopped.load(Ordering::SeqCst) {
                self.core.jobs_must_be_stopped.store(true, Ordering::SeqCst);
                // This introduces a benign race, but it's the best we can do. When we have
                // multiple errors of the same severity that is at least CRITICAL, we'll end up
                // saving (above) and propagating (in 'awaitQuiescence') the most severe one we
                // see, but the set of errors we see is non-deterministic and is at the mercy of
                // how quickly the calling thread of 'awaitQuiescence' can do its thing after
                // this 'notify' call.
                self.core.zero_remaining_tasks.signal_all();
            }
        }
    }

    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:382 AbstractQueueVisitor.recordError
    fn record_error(&self, e: Throwable) {
        // If threadInterrupted is true, then RejectedExecutionExceptions are expected. There's
        // no need to remember them, but there is a need to call decrementRemainingTasks.
        if !(e.downcast_ref::<RejectedExecutionException>().is_some()
            && self.core.thread_interrupted.load(Ordering::SeqCst))
        {
            let classification = self.core.error_classifier.classify(&e);
            let saved = Saved::new(e, classification);
            *self.core.catastrophe.lock() = Some(Arc::clone(&saved));
            self.save_unhandled(saved, false);
        }
        self.decrement_remaining_tasks();
    }

    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:457 AbstractQueueVisitor.addJob
    fn add_job(&self, thread: ThreadId) {
        self.core
            .jobs
            .lock()
            .entry(thread)
            .or_insert_with(|| (ThreadInterrupt::current(), 0))
            .1 += 1;
    }

    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:461 AbstractQueueVisitor.removeJob
    fn remove_job(&self, thread: ThreadId) {
        let mut jobs = self.core.jobs.lock();
        let count = jobs.get_mut(&thread).expect("a job of this thread");
        count.1 -= 1;
        if count.1 == 0 {
            jobs.remove(&thread);
        }
    }

    /// Set an internal flag to show that an interrupt was detected.
    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:468 AbstractQueueVisitor.setInterrupted
    pub fn set_interrupted(&self) {
        self.core.thread_interrupted.store(true, Ordering::SeqCst);
    }

    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:472 AbstractQueueVisitor.decrementRemainingTasks
    fn decrement_remaining_tasks(&self) {
        // This decrement statement may result in remainingTasks.get() == 0, so it must be
        // checked and the zeroRemainingTasks condition object notified if that condition is
        // obtained.
        let tasks = self.core.remaining_tasks.fetch_sub(1, Ordering::SeqCst) - 1;
        check_state!(
            tasks >= 0,
            "Decrementing remaining tasks counter resulted in impossible negative number."
        );
        if tasks == 0 {
            let _g = self.core.zero_remaining_tasks.lock();
            self.core.zero_remaining_tasks.signal_all();
        }
    }

    /// The base class's `blockNewActions()`: if this returns true, don't enqueue new actions.
    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:489 AbstractQueueVisitor.blockNewActions
    pub fn default_block_new_actions(&self) -> bool {
        self.is_interrupted()
            || (self.core.has_unhandled.load(Ordering::SeqCst)
                && self.core.exception_handling_mode == ExceptionHandlingMode::FailFast)
    }

    /// Get the value of the interrupted flag.
    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:508 AbstractQueueVisitor.isInterrupted
    pub fn is_interrupted(&self) -> bool {
        self.core.thread_interrupted.load(Ordering::SeqCst)
    }

    /// Get number of jobs remaining. Note that this can increase in value if running tasks
    /// submit further jobs.
    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:516 AbstractQueueVisitor.getTaskCount
    pub fn get_task_count(&self) -> i64 {
        self.core.remaining_tasks.load(Ordering::SeqCst)
    }

    /// Waits, without a limit and through interrupts (the interrupt status is set again on
    /// return), until no task handed to the visitor is left: each one has run and been
    /// dropped, or was refused and taken off the count by `record_error`. Unlike
    /// `awaitQuiescence` it neither stops at `jobsMustBeStopped` nor throws a saved error.
    ///
    /// PORT: Blaze only, no Java counterpart. A Java task keeps the objects it reads alive by
    /// reference, so its caller need not outwait it; a Rust caller whose tasks borrow its state
    /// must (blaze_rules includescanning/legacy_include_scanner.rs `AwaitTasksOnExit`).
    ///
    /// When this returns, every task handed to the visitor has been dropped only if the
    /// executor service drops a runnable it does not run: in particular, an `execute` that
    /// panics must drop the runnable before the panic leaves it. A refused task that the
    /// executor keeps is off the count (`record_error`) yet still alive. The four include
    /// scanning pools (IncludeScanningModule.java:326-351) meet this; a `ThreadPoolExecutor`
    /// over a queue that holds tasks does not, as it queues the runnable and then panics when it
    /// cannot start a worker (thread_pool_executor.rs:695-699).
    pub fn await_no_remaining_tasks(&self) {
        let monitor = &self.core.zero_remaining_tasks;
        let mut g = monitor.lock();
        monitor.wait_while_uninterruptibly(&mut g, |_| {
            self.core.remaining_tasks.load(Ordering::SeqCst) != 0
        });
    }

    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:520 AbstractQueueVisitor.getExecutorService
    pub fn get_executor_service(&self) -> &Arc<dyn ExecutorService> {
        &self.core.executor_service
    }

    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:540 AbstractQueueVisitor.markFutureDone
    fn mark_future_done(&self, key: usize) {
        self.decrement_remaining_tasks();
        let _read = self.core.outstanding_futures_lock.read_recursive();
        if self.core.thread_interrupted.load(Ordering::SeqCst) {
            // Since futures get worked on asynchronously, there is an inherent race between this
            // method being called and the future getting canceled. If we get here, the other
            // thread either already attempted to cancel the future, or is just about to do so.
            // In either case, no need to throw or do anything with outstandingFutures here.
            return;
        }
        self.core.outstanding_futures.lock().remove(&key);
    }

    /// Whether all running and pending jobs will be stopped or cancelled. Also newly submitted
    /// tasks will be rejected if this is true.
    ///
    /// This function returns the CURRENT state of whether jobs should be stopped. If the value
    /// is false right now, it may be changed to true by another thread later.
    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:564 AbstractQueueVisitor.mustJobsBeStopped
    pub fn must_jobs_be_stopped(&self) -> bool {
        self.core.jobs_must_be_stopped.load(Ordering::SeqCst)
    }

    /// Waits for the task queue to drain. Then if the visitor owns its executor service, shuts it
    /// down and waits for it to terminate. Throws (the same) unchecked exception if any worker
    /// thread failed unexpectedly.
    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:573 AbstractQueueVisitor.awaitTermination
    pub fn await_termination(&self, interrupt_workers: bool) -> Result<(), InterruptedException> {
        self.really_await_termination(interrupt_workers);

        if self.is_interrupted() {
            // Set interrupted bit on current thread so that callers can see that it was
            // interrupted. Note that if the thread was interrupted while awaiting termination,
            // we might not hit this code path, but then the current thread's interrupt bit is
            // already set, so we are fine.
            thread_interrupt::interrupt_current();
        }
        // Throw the first unhandled (worker thread) exception in the main thread. We throw an
        // unchecked exception instead of InterruptedException if both are present because an
        // unchecked exception may indicate a catastrophic failure that should shut down the
        // program. The caller can check the interrupted bit if they will handle the unchecked
        // exception without crashing.
        let unhandled = self.core.unhandled.lock().clone();
        if let Some(unhandled) = unhandled {
            unhandled.rethrow();
        }

        if thread_interrupt::interrupted() {
            return Err(InterruptedException);
        }
        Ok(())
    }

    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:593 AbstractQueueVisitor.reallyAwaitTermination
    fn really_await_termination(&self, interrupt_workers: bool) {
        if interrupt_workers && !self.core.jobs.lock().is_empty() {
            self.interrupt_in_flight_tasks();
        }
        if interrupt_workers {
            // If the computation is done, this does nothing because there are no outstanding
            // futures. Do not predicate on outstandingFutures.isEmpty() here: in the case of an
            // interrupt, there may still be threads concurrently adding futures to the set, and
            // we need to make sure that those are canceled correctly.
            self.cancel_all_futures();
        }

        if self.is_interrupted() {
            self.core.interrupted_latch.count_down();
        }

        if let Some(catastrophe) = self.catastrophe() {
            catastrophe.rethrow();
        }
        {
            let monitor = &self.core.zero_remaining_tasks;
            let mut g = monitor.lock();
            loop {
                match monitor.wait_while_interruptibly(
                    &mut g,
                    |_| self.core.remaining_tasks.load(Ordering::SeqCst) != 0,
                    None,
                ) {
                    Ok(_) => break,
                    Err(InterruptedException) => self.set_interrupted(),
                }
            }
        }

        if self.core.executor_ownership == ExecutorOwnership::Private {
            self.core.hooks.shutdown_executor_service(self);
        }
    }

    /// The base class's `shutdownExecutorService(catastrophe)`, with the visitor's catastrophe.
    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:630 AbstractQueueVisitor.shutdownExecutorService
    pub fn default_shutdown_executor_service(&self) {
        let catastrophe = self.catastrophe();
        self.core.executor_service.shutdown();
        loop {
            if let Some(catastrophe) = &catastrophe {
                catastrophe.rethrow();
            }
            match self.core.executor_service.await_termination(None) {
                Ok(_) => break,
                Err(InterruptedException) => self.set_interrupted(),
            }
        }
    }

    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:643 AbstractQueueVisitor.interruptInFlightTasks
    fn interrupt_in_flight_tasks(&self) {
        let this_thread = std::thread::current().id();
        let threads: Vec<ThreadInterrupt> = self
            .core
            .jobs
            .lock()
            .iter()
            .filter(|(id, _)| **id != this_thread)
            .map(|(_, (interrupt, _))| interrupt.clone())
            .collect();
        for thread in threads {
            thread.interrupt();
        }
    }

    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:652 AbstractQueueVisitor.cancelAllFutures
    fn cancel_all_futures(&self) {
        // Nobody else can modify outstandingFutures while this thread is holding the write lock.
        //
        // PORT: the futures are taken out of the set under the write lock and cancelled after it
        // is released. A cancel runs the future's listener (`markFutureDone`) on this thread,
        // which takes the read lock: Java's `ReentrantReadWriteLock` lets the writing thread
        // take it, `parking_lot`'s lock does not. The set is empty by then, so no other thread
        // can reach a future being cancelled through it, as under Java's lock.
        let futures: Vec<Arc<dyn ListenableFuture>> = {
            let _write = self.core.outstanding_futures_lock.write();
            self.core
                .outstanding_futures
                .lock()
                .drain()
                .map(|(_, f)| f)
                .collect()
        };
        for future in futures {
            future.cancel(true);
        }
    }
}

impl Executor for AbstractQueueVisitor {
    /// Schedules a runnable to be executed in a worker thread.
    ///
    /// The runnable is not guaranteed to be executed since it is possible that the thread where
    /// the runnable is scheduled blocks new actions or has already been interrupted.
    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:317 AbstractQueueVisitor.execute
    fn execute(&self, runnable: Runnable) {
        let executor_service = Arc::clone(&self.core.executor_service);
        self.execute_with_executor_service(runnable, &executor_service);
    }
}

impl QuiescingExecutor for AbstractQueueVisitor {
    // PORT: readable through the trait (see the trait); a subclass's override answers.
    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:489 AbstractQueueVisitor.blockNewActions
    fn block_new_actions(&self) -> bool {
        self.core.hooks.block_new_actions(self)
    }

    // PORT: readable through the trait (see the trait): `catastrophe != null`, the field of
    // AbstractQueueVisitor.java:71, read at :264, :289 and :611.
    fn has_catastrophe(&self) -> bool {
        self.catastrophe().is_some()
    }

    // PORT: no Java counterpart (blocking engine, deleted in stage 7; see the trait).
    fn executor_services(&self) -> Vec<Arc<dyn ExecutorService>> {
        vec![Arc::clone(&self.core.executor_service)]
    }

    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:263 AbstractQueueVisitor.awaitQuiescence
    fn await_quiescence(&self, interrupt_workers: bool) -> Result<(), InterruptedException> {
        if let Some(catastrophe) = self.catastrophe() {
            catastrophe.rethrow();
        }
        let monitor = &self.core.zero_remaining_tasks;
        let mut g = monitor.lock();
        let waited =
            monitor.wait_while_interruptibly(&mut g, |_| self.remaining_or_stopped(), None);
        drop(g);
        if waited.is_err() {
            // Mark the visitor, so that it's known to be interrupted, and then break out of
            // here, stop the worker threads and return ASAP, sending the interruption to the
            // parent thread.
            self.set_interrupted();
        }

        self.await_termination(interrupt_workers)
    }

    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:287 AbstractQueueVisitor.awaitQuiescenceWithoutShutdown
    fn await_quiescence_without_shutdown(
        &self,
        _interrupt_workers: bool,
    ) -> Result<(), InterruptedException> {
        if let Some(catastrophe) = self.catastrophe() {
            catastrophe.rethrow();
        }
        let monitor = &self.core.zero_remaining_tasks;
        let mut g = monitor.lock();
        monitor
            .wait_while_interruptibly(&mut g, |_| self.remaining_or_stopped(), None)
            .map(|_| ())
    }

    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:525 AbstractQueueVisitor.dependOnFuture
    fn depend_on_future(
        &self,
        future: Arc<dyn ListenableFuture>,
    ) -> Result<(), InterruptedException> {
        let _read = self.core.outstanding_futures_lock.read_recursive();
        if self.core.thread_interrupted.load(Ordering::SeqCst) {
            future.cancel(true);
            return Err(InterruptedException);
        }
        self.core.remaining_tasks.fetch_add(1, Ordering::SeqCst);
        let key = Arc::as_ptr(&future) as *const () as usize;
        self.core
            .outstanding_futures
            .lock()
            .insert(key, Arc::clone(&future));
        let visitor = self.clone();
        future.add_listener(Box::new(move || visitor.mark_future_done(key)));
        Ok(())
    }

    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:496 AbstractQueueVisitor.getExceptionLatchForTestingOnly
    fn get_exception_latch_for_testing_only(&self) -> Arc<CountDownLatch> {
        Arc::clone(&self.core.exception_latch)
    }

    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:502 AbstractQueueVisitor.getInterruptionLatchForTestingOnly
    fn get_interruption_latch_for_testing_only(&self) -> Arc<CountDownLatch> {
        Arc::clone(&self.core.interrupted_latch)
    }
}
