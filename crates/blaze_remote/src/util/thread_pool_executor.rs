//! The part of `java.util.concurrent.ThreadPoolExecutor` that `RemoteModule.executorService`
//! uses: a pool of named threads with a core and a maximum size, an unbounded queue, and a
//! keep-alive after which idle threads (core threads too, with `allowCoreThreadTimeOut`) exit.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

type Task = Box<dyn FnOnce() + Send + 'static>;

struct State {
    queue: VecDeque<Task>,
    /// Live worker threads (`workerCount`).
    workers: usize,
    core_pool_size: usize,
    maximum_pool_size: usize,
    allow_core_thread_time_out: bool,
    shutdown: bool,
    /// The `%d` of the next thread's name (`ThreadFactoryBuilder.setNameFormat`).
    next_thread_number: usize,
}

struct Shared {
    state: Mutex<State>,
    /// Signals idle workers: a task was queued, or a size changed.
    work: Condvar,
    keep_alive: Duration,
    name_format: String,
}

/// `new ThreadPoolExecutor(core, max, keepAlive, unit, new LinkedBlockingQueue<>(), threadFactory)`.
// Java: java/util/concurrent/ThreadPoolExecutor.java ThreadPoolExecutor
pub struct ThreadPoolExecutor {
    shared: Arc<Shared>,
}

impl std::fmt::Debug for ThreadPoolExecutor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let state = self.state();
        f.debug_struct("ThreadPoolExecutor")
            .field("core_pool_size", &state.core_pool_size)
            .field("maximum_pool_size", &state.maximum_pool_size)
            .field("workers", &state.workers)
            .finish_non_exhaustive()
    }
}

impl ThreadPoolExecutor {
    /// `name_format`: the threads' names, `%d` being the number of the thread in the pool,
    /// from 0 (`new ThreadFactoryBuilder().setNameFormat(nameFormat)`).
    ///
    /// Panics with `IllegalArgumentException` and its message as the JDK constructor throws it
    /// (the sizes cannot be negative here, nor the keep-alive).
    // Java: java/util/concurrent/ThreadPoolExecutor.java:1247 ThreadPoolExecutor.<init> (JDK 25.0.1)
    pub fn new(
        core_pool_size: usize,
        maximum_pool_size: usize,
        keep_alive: Duration,
        name_format: &str,
    ) -> ThreadPoolExecutor {
        if maximum_pool_size == 0 {
            panic!("IllegalArgumentException: maximumPoolSize must be positive");
        }
        if maximum_pool_size < core_pool_size {
            panic!(
                "IllegalArgumentException: maximumPoolSize must be greater than or equal to \
                 corePoolSize"
            );
        }
        ThreadPoolExecutor {
            shared: Arc::new(Shared {
                state: Mutex::new(State {
                    queue: VecDeque::new(),
                    workers: 0,
                    core_pool_size,
                    maximum_pool_size,
                    allow_core_thread_time_out: false,
                    shutdown: false,
                    next_thread_number: 0,
                }),
                work: Condvar::new(),
                keep_alive,
                name_format: name_format.to_string(),
            }),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.shared.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `allowCoreThreadTimeOut(value)`: `IllegalArgumentException` when core threads would time
    /// out with a zero keep-alive.
    // Java: java/util/concurrent/ThreadPoolExecutor.java:1609 ThreadPoolExecutor.allowCoreThreadTimeOut (JDK 25.0.1)
    pub fn allow_core_thread_time_out(&self, value: bool) {
        if value && self.shared.keep_alive.is_zero() {
            panic!("IllegalArgumentException: Core threads must have nonzero keep alive times");
        }
        self.state().allow_core_thread_time_out = value;
        self.shared.work.notify_all();
    }

    // Java: java/util/concurrent/ThreadPoolExecutor.java ThreadPoolExecutor.getCorePoolSize
    pub fn get_core_pool_size(&self) -> usize {
        self.state().core_pool_size
    }

    // Java: java/util/concurrent/ThreadPoolExecutor.java ThreadPoolExecutor.getMaximumPoolSize
    pub fn get_maximum_pool_size(&self) -> usize {
        self.state().maximum_pool_size
    }

    /// `getPoolSize()`: how many worker threads are alive.
    // Java: java/util/concurrent/ThreadPoolExecutor.java ThreadPoolExecutor.getPoolSize
    pub fn get_pool_size(&self) -> usize {
        self.state().workers
    }

    /// `setCorePoolSize(corePoolSize)`: `IllegalArgumentException` when it exceeds the maximum.
    /// Growing starts threads for the queued tasks; shrinking lets the extra threads exit when
    /// idle.
    // Java: java/util/concurrent/ThreadPoolExecutor.java:1503 ThreadPoolExecutor.setCorePoolSize (JDK 25.0.1)
    pub fn set_core_pool_size(&self, core_pool_size: usize) {
        let mut state = self.state();
        if state.maximum_pool_size < core_pool_size {
            panic!(
                "IllegalArgumentException: corePoolSize must be less than or equal to \
                 maximumPoolSize"
            );
        }
        let old = state.core_pool_size;
        state.core_pool_size = core_pool_size;
        if core_pool_size > old {
            // How many threads to add is a guess: one per queued task, up to the new core
            // size, and none once the queue is empty.
            let mut k = (core_pool_size - old).min(state.queue.len());
            while k > 0 && !state.queue.is_empty() && state.workers < core_pool_size {
                self.add_worker(&mut *state, None);
                k -= 1;
            }
        }
        drop(state);
        // interruptIdleWorkers(): idle workers re-check the pool's sizes.
        self.shared.work.notify_all();
    }

    /// `setMaximumPoolSize(maximumPoolSize)`: `IllegalArgumentException` when it is not positive
    /// or below the core size.
    // Java: java/util/concurrent/ThreadPoolExecutor.java:1631 ThreadPoolExecutor.setMaximumPoolSize (JDK 25.0.1)
    pub fn set_maximum_pool_size(&self, maximum_pool_size: usize) {
        let mut state = self.state();
        if maximum_pool_size == 0 {
            panic!("IllegalArgumentException: maximumPoolSize must be positive");
        }
        if maximum_pool_size < state.core_pool_size {
            panic!(
                "IllegalArgumentException: maximumPoolSize must be greater than or equal to \
                 corePoolSize"
            );
        }
        state.maximum_pool_size = maximum_pool_size;
        drop(state);
        self.shared.work.notify_all();
    }

    /// `execute(task)`: a new thread when fewer than the core size run, else the queue (with a
    /// thread started if none is left). `RejectedExecutionException` after `shutdown`.
    // Java: java/util/concurrent/ThreadPoolExecutor.java ThreadPoolExecutor.execute
    pub fn execute(&self, task: impl FnOnce() + Send + 'static) {
        let mut state = self.state();
        if state.shutdown {
            panic!("RejectedExecutionException");
        }
        if state.workers < state.core_pool_size {
            self.add_worker(&mut *state, Some(Box::new(task)));
            return;
        }
        state.queue.push_back(Box::new(task));
        if state.workers == 0 {
            self.add_worker(&mut *state, None);
        }
        drop(state);
        self.shared.work.notify_one();
    }

    /// `shutdown()`: queued tasks still run, new ones are rejected, idle threads exit.
    // Java: java/util/concurrent/ThreadPoolExecutor.java ThreadPoolExecutor.shutdown
    pub fn shutdown(&self) {
        self.state().shutdown = true;
        self.shared.work.notify_all();
    }

    fn add_worker(&self, state: &mut State, first_task: Option<Task>) {
        let name = self
            .shared
            .name_format
            .replace("%d", &state.next_thread_number.to_string());
        state.next_thread_number += 1;
        state.workers += 1;
        let shared = self.shared.clone();
        let spawned = std::thread::Builder::new()
            .name(name)
            .spawn(move || run_worker(&shared, first_task));
        if spawned.is_err() {
            // addWorkerFailed: the thread could not start.
            state.workers -= 1;
        }
    }
}

/// `runWorker(w)`: the first task, then tasks from the queue until `getTask` returns none.
// Java: java/util/concurrent/ThreadPoolExecutor.java ThreadPoolExecutor.runWorker
fn run_worker(shared: &Shared, first_task: Option<Task>) {
    if let Some(task) = first_task {
        run_task(task);
    }
    while let Some(task) = get_task(shared) {
        run_task(task);
    }
}

/// A task's panic ends the task, not the pool (Java: the worker dies and is replaced; the
/// exception goes to the thread's uncaught-exception handler).
fn run_task(task: Task) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(task));
}

/// `getTask()`: the next queued task, waiting at most the keep-alive when this worker may time
/// out; `None` (and one worker less) when it timed out, the pool shrank below it or shut down.
// Java: java/util/concurrent/ThreadPoolExecutor.java ThreadPoolExecutor.getTask
fn get_task(shared: &Shared) -> Option<Task> {
    let mut state = shared.state.lock().unwrap_or_else(|e| e.into_inner());
    let mut timed_out = false;
    loop {
        if state.shutdown && state.queue.is_empty() {
            state.workers -= 1;
            return None;
        }
        let timed = state.allow_core_thread_time_out || state.workers > state.core_pool_size;
        if (state.workers > state.maximum_pool_size || (timed && timed_out))
            && (state.workers > 1 || state.queue.is_empty())
        {
            state.workers -= 1;
            return None;
        }
        if let Some(task) = state.queue.pop_front() {
            return Some(task);
        }
        if timed {
            let (guard, result) = shared
                .work
                .wait_timeout(state, shared.keep_alive)
                .unwrap_or_else(|e| e.into_inner());
            state = guard;
            timed_out = result.timed_out();
        } else {
            state = shared.work.wait(state).unwrap_or_else(|e| e.into_inner());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    // PORT: not a test of Bazel's; the pool's contract as RemoteModule uses it.
    #[test]
    fn runs_tasks_on_named_threads_and_resizes() {
        let pool = ThreadPoolExecutor::new(2, 2, Duration::from_millis(50), "remote-executor-%d");
        pool.allow_core_thread_time_out(true);
        let (tx, rx) = mpsc::channel();
        for _ in 0..4 {
            let tx = tx.clone();
            pool.execute(move || {
                tx.send(std::thread::current().name().unwrap().to_string())
                    .unwrap();
            });
        }
        let mut names: Vec<String> = (0..4).map(|_| rx.recv().unwrap()).collect();
        names.sort();
        names.dedup();
        assert!(
            names
                .iter()
                .all(|n| n == "remote-executor-0" || n == "remote-executor-1"),
            "{names:?}"
        );
        // Growing: raise the maximum first, then the core size (as RemoteModule does).
        pool.set_maximum_pool_size(5);
        pool.set_core_pool_size(5);
        assert_eq!(pool.get_core_pool_size(), 5);
        assert_eq!(pool.get_maximum_pool_size(), 5);
        // Shrinking: the core size first.
        pool.set_core_pool_size(1);
        pool.set_maximum_pool_size(1);
        assert_eq!(
            (pool.get_core_pool_size(), pool.get_maximum_pool_size()),
            (1, 1)
        );
        // Idle threads time out.
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(pool.get_pool_size(), 0);
        pool.shutdown();
    }

    // PORT: not tests of Bazel's; the JDK 25.0.1 messages of the argument checks.
    #[test]
    #[should_panic(
        expected = "IllegalArgumentException: corePoolSize must be less than or equal to \
                    maximumPoolSize"
    )]
    fn core_size_above_maximum_is_refused() {
        let pool = ThreadPoolExecutor::new(1, 1, Duration::from_secs(60), "t-%d");
        pool.set_core_pool_size(2);
    }

    #[test]
    #[should_panic(
        expected = "IllegalArgumentException: maximumPoolSize must be greater than or equal to \
                    corePoolSize"
    )]
    fn maximum_below_core_size_is_refused() {
        let pool = ThreadPoolExecutor::new(2, 2, Duration::from_secs(60), "t-%d");
        pool.set_maximum_pool_size(1);
    }

    #[test]
    #[should_panic(expected = "IllegalArgumentException: maximumPoolSize must be positive")]
    fn zero_maximum_is_refused() {
        ThreadPoolExecutor::new(0, 0, Duration::from_secs(60), "t-%d");
    }

    #[test]
    #[should_panic(
        expected = "IllegalArgumentException: Core threads must have nonzero keep alive times"
    )]
    fn core_time_out_needs_a_keep_alive() {
        let pool = ThreadPoolExecutor::new(1, 1, Duration::ZERO, "t-%d");
        pool.allow_core_thread_time_out(true);
    }
}
