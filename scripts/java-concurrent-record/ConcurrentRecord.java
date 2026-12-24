// Prints what the JDK it runs on does in a few java.util.concurrent cases, as expected values
// for crates/blaze_util/src/concurrent (thread_pool_executor.rs, synchronous_queue.rs,
// fork_join_pool.rs, direct_executor_service.rs, thread_local_random.rs, listenable_future.rs,
// thread_per_task_executor.rs), including Executors.newFixedThreadPool and
// AbstractExecutorService.invokeAll.
// See
// `record help`. One line per case, tab-separated, the first cell naming the case. In a
// message a backslash is doubled and a line break is written as \n; an identity hash after an
// '@' is written as @HASH.
import com.google.common.util.concurrent.Futures;
import com.google.common.util.concurrent.MoreExecutors;
import com.google.common.util.concurrent.SettableFuture;
import com.google.common.util.concurrent.ThreadFactoryBuilder;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.Callable;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.ForkJoinPool;
import java.util.concurrent.ForkJoinTask;
import java.util.concurrent.ForkJoinWorkerThread;
import java.util.concurrent.Future;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.RejectedExecutionException;
import java.util.concurrent.SynchronousQueue;
import java.util.concurrent.ThreadFactory;
import java.util.concurrent.ThreadLocalRandom;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicLong;
import java.util.concurrent.atomic.AtomicReference;
import java.util.function.Supplier;

public class ConcurrentRecord {
  static String clean(String m) {
    if (m == null) {
      return "null";
    }
    return m.replace("\\", "\\\\").replace("\n", "\\n").replaceAll("@[0-9a-f]+", "@HASH");
  }

  static String thrown(Throwable t) {
    return t.getClass().getName() + "\tmessage=[" + clean(t.getMessage()) + "]\ttoString=["
        + clean(t.toString()) + "]";
  }

  static void line(String... cells) {
    System.out.println(String.join("\t", cells));
  }

  /** A task whose toString is fixed, so that a rejection message can be recorded. */
  static Runnable named(String name, Runnable body) {
    return new Runnable() {
      @Override
      public void run() {
        body.run();
      }

      @Override
      public String toString() {
        return name;
      }
    };
  }

  static void waitUntilWaiting(Thread t) throws InterruptedException {
    long deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(30);
    while (t.getState() != Thread.State.WAITING) {
      if (System.nanoTime() > deadline) {
        throw new IllegalStateException("thread did not wait: " + t.getName());
      }
      Thread.sleep(1);
    }
  }

  // allowCoreThreadTimeOut(true) on a pool with a zero keep-alive time.
  static void allowCoreThreadTimeOut() {
    ThreadPoolExecutor pool =
        new ThreadPoolExecutor(1, 1, 0L, TimeUnit.SECONDS, new LinkedBlockingQueue<>());
    try {
      pool.allowCoreThreadTimeOut(true);
      line("allowCoreThreadTimeOut", "keepAlive=0", "accepted");
    } catch (Throwable t) {
      line("allowCoreThreadTimeOut", "keepAlive=0", thrown(t));
    }
    pool.shutdown();
  }

  static void tryExecute(String label, ThreadPoolExecutor pool) {
    try {
      pool.execute(named("TASK", () -> {}));
      line("abortPolicy", label, "accepted");
    } catch (RejectedExecutionException e) {
      line("abortPolicy", label, thrown(e));
    }
  }

  // The default handler's exception: after shutdown with no thread, after shutdown with a task
  // still running, and on a running pool at its maximum whose SynchronousQueue has no taker.
  static void abortPolicy() throws Exception {
    ThreadPoolExecutor idle =
        new ThreadPoolExecutor(1, 1, 0L, TimeUnit.SECONDS, new LinkedBlockingQueue<>());
    idle.shutdown();
    tryExecute("shutdown-no-thread", idle);

    Object release = new Object();
    AtomicReference<Boolean> go = new AtomicReference<>(false);
    Runnable blocker = () -> {
      synchronized (release) {
        while (!go.get()) {
          try {
            release.wait();
          } catch (InterruptedException e) {
            return;
          }
        }
      }
    };
    ThreadPoolExecutor busy =
        new ThreadPoolExecutor(1, 1, 0L, TimeUnit.SECONDS, new LinkedBlockingQueue<>());
    busy.execute(blocker);
    while (busy.getActiveCount() != 1) {
      Thread.sleep(1);
    }
    busy.shutdown();
    tryExecute("shutdown-task-running", busy);

    ThreadPoolExecutor full =
        new ThreadPoolExecutor(1, 1, 0L, TimeUnit.SECONDS, new SynchronousQueue<>());
    full.execute(blocker);
    while (full.getActiveCount() != 1) {
      Thread.sleep(1);
    }
    tryExecute("running-at-maximum", full);

    synchronized (release) {
      go.set(true);
      release.notifyAll();
    }
    busy.awaitTermination(30, TimeUnit.SECONDS);
    full.shutdown();
    full.awaitTermination(30, TimeUnit.SECONDS);
  }

  // SynchronousQueue (default constructor): two takers waiting, the second after the first,
  // then two offers; three puts waiting in order a, b, c, then poll and drainTo; and offer and
  // poll with no partner.
  static void synchronousQueue() throws Exception {
    SynchronousQueue<String> q = new SynchronousQueue<>();
    line("synchronousQueue", "no-partner", "offer=" + q.offer("x"), "poll=" + q.poll());

    String[] got = new String[2];
    Thread[] takers = new Thread[2];
    for (int i = 0; i < 2; i++) {
      int k = i;
      takers[i] = new Thread(() -> {
        try {
          got[k] = q.take();
        } catch (InterruptedException e) {
          got[k] = "interrupted";
        }
      }, "taker-" + (i + 1));
      takers[i].start();
      waitUntilWaiting(takers[i]);
    }
    boolean first = q.offer("one");
    takers[1].join(100);
    takers[0].join(100);
    boolean second = q.offer("two");
    for (Thread t : takers) {
      t.join(30_000);
    }
    line("synchronousQueue", "two-waiting-takers-then-two-offers",
        "offers=" + first + "," + second,
        "taker-1(first to wait)=" + got[0], "taker-2(second to wait)=" + got[1]);

    List<Thread> putters = new ArrayList<>();
    for (String e : new String[] {"a", "b", "c"}) {
      Thread t = new Thread(() -> {
        try {
          q.put(e);
        } catch (InterruptedException ignored) {
          // Not reached: nobody interrupts.
        }
      }, "putter-" + e);
      t.start();
      waitUntilWaiting(t);
      putters.add(t);
    }
    String polled = q.poll();
    List<String> drained = new ArrayList<>();
    int n = q.drainTo(drained);
    for (Thread t : putters) {
      t.join(30_000);
    }
    line("synchronousQueue", "three-waiting-puts-a-b-c-then-poll-and-drainTo",
        "poll=" + polled, "drainTo=" + n + ":" + String.join(",", drained));
  }

  static void waitUntilParked(Thread t) throws InterruptedException {
    long deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(30);
    while (t.getState() != Thread.State.WAITING && t.getState() != Thread.State.TIMED_WAITING) {
      if (System.nanoTime() > deadline) {
        throw new IllegalStateException("thread did not park: " + t.getName());
      }
      Thread.sleep(1);
    }
  }

  /** A worker thread named on construction, as NamedForkJoinPool's. */
  static final class NamedWorker extends ForkJoinWorkerThread {
    NamedWorker(ForkJoinPool pool, String name) {
      super(pool);
      setName(name);
    }
  }

  // The pool NamedForkJoinPool.newNamedPool(name, 2) builds (NamedForkJoinPool.java:34-39 and
  // :65-67 at the pin): parallelism 2 (LabelVisitor.java:249-250 uses it above one thread), a
  // factory naming its n-th thread name + "-" + n from 0, no uncaught exception handler,
  // asyncMode false. Its worker threads are daemon threads.
  static ExecutorService namedForkJoinPool() {
    AtomicLong next = new AtomicLong(0L);
    return new ForkJoinPool(
        2, pool -> new NamedWorker(pool, String.format("probe-%s", next.getAndIncrement())),
        null, false);
  }

  // Executors.newSingleThreadExecutor with a factory naming its n-th thread "probe " + n
  // (LabelVisitor.java:254-256 passes ThreadFactoryBuilder.setNameFormat(THREAD_NAME + " %d")),
  // whose threads are daemon threads here so that the JVM can end.
  static ExecutorService singleThreadExecutor() {
    AtomicLong next = new AtomicLong(0L);
    return Executors.newSingleThreadExecutor(r -> {
      Thread t = new Thread(r, "probe " + next.getAndIncrement());
      t.setDaemon(true);
      return t;
    });
  }

  // A worker's leftover interrupt flag: task 1 calls Thread.currentThread().interrupt() and
  // returns normally; task 2 prints whether it ran on task 1's thread and whether its thread is
  // interrupted. Task 2 is submitted by task 1 before it interrupts itself
  // ("submitted-by-task-1"), forked by task 1 as ForkJoinTask.adapt(task2).fork() before it
  // interrupts itself ("forked-by-task-1", ForkJoinPool only: ForkJoinQuiescingExecutor.java:81-83
  // forks from a worker of its pool), or submitted by the main thread once task 1 has returned
  // and its thread is parked ("submitted-when-parked"). An attempt whose two tasks ran on
  // different threads is repeated on a new pool, at most 100 attempts.
  static void leftoverInterrupt(String poolLabel, Supplier<ExecutorService> maker,
      String... variants) throws Exception {
    for (String how : variants) {
      boolean byTask1 = how.equals("submitted-by-task-1");
      boolean forkedByTask1 = how.equals("forked-by-task-1");
      for (int attempt = 1; ; attempt++) {
        ExecutorService pool = maker.get();
        Thread[] thread1 = new Thread[1];
        String[] name2 = new String[1];
        boolean[] interrupted2 = new boolean[1];
        CountDownLatch done1 = new CountDownLatch(1);
        CountDownLatch done2 = new CountDownLatch(1);
        Runnable task2 = () -> {
          name2[0] = Thread.currentThread().getName();
          interrupted2[0] = Thread.currentThread().isInterrupted();
          done2.countDown();
        };
        pool.execute(() -> {
          thread1[0] = Thread.currentThread();
          if (byTask1) {
            pool.execute(task2);
          }
          if (forkedByTask1) {
            ForkJoinTask.adapt(task2).fork();
          }
          Thread.currentThread().interrupt();
          done1.countDown();
        });
        if (!done1.await(30, TimeUnit.SECONDS)) {
          throw new IllegalStateException("task 1 did not run");
        }
        if (!byTask1 && !forkedByTask1) {
          waitUntilParked(thread1[0]);
          pool.execute(task2);
        }
        if (!done2.await(30, TimeUnit.SECONDS)) {
          throw new IllegalStateException("task 2 did not run");
        }
        pool.shutdown();
        pool.awaitTermination(30, TimeUnit.SECONDS);
        boolean same = thread1[0].getName().equals(name2[0]);
        if (same || attempt == 100) {
          line("leftoverInterrupt", poolLabel, how, "attempts=" + attempt,
              "sameThread=" + same, "task2.isInterrupted=" + interrupted2[0]);
          break;
        }
      }
    }
  }

  static void tryDirectExecute(String label, ExecutorService e) {
    try {
      e.execute(() -> {});
      line("directExecutorService", label, "accepted");
    } catch (RejectedExecutionException x) {
      line("directExecutorService", label, thrown(x));
    }
  }

  // Guava's MoreExecutors.newDirectExecutorService() as the install base's A-server.jar ships
  // it: the rejection after shutdown and after shutdownNow (and what shutdownNow returns); a
  // task that throws, seen by the caller, and the state after it; isTerminated after shutdown
  // while a task runs on another thread, and once it has ended.
  static void directExecutorService() throws Exception {
    ExecutorService shut = MoreExecutors.newDirectExecutorService();
    shut.shutdown();
    tryDirectExecute("after-shutdown", shut);
    ExecutorService now = MoreExecutors.newDirectExecutorService();
    line("directExecutorService", "shutdownNow", "returned=" + now.shutdownNow().size());
    tryDirectExecute("after-shutdownNow", now);

    ExecutorService throwing = MoreExecutors.newDirectExecutorService();
    try {
      throwing.execute(() -> {
        throw new IllegalStateException("from the task");
      });
      line("directExecutorService", "throwing-task", "returned normally");
    } catch (Throwable t) {
      throwing.shutdown();
      line("directExecutorService", "throwing-task", thrown(t),
          "isTerminated-after-shutdown=" + throwing.isTerminated());
    }

    ExecutorService busy = MoreExecutors.newDirectExecutorService();
    CountDownLatch started = new CountDownLatch(1);
    CountDownLatch release = new CountDownLatch(1);
    Thread runner = new Thread(() -> busy.execute(() -> {
      started.countDown();
      try {
        release.await();
      } catch (InterruptedException ignored) {
        // Not reached: nobody interrupts.
      }
    }), "direct-runner");
    runner.start();
    started.await();
    busy.shutdown();
    boolean during = busy.isTerminated();
    boolean awaitShort = busy.awaitTermination(100, TimeUnit.MILLISECONDS);
    release.countDown();
    runner.join(30_000);
    line("directExecutorService", "shutdown-task-running",
        "isTerminated=" + during, "awaitTermination(100ms)=" + awaitShort,
        "after-task-isTerminated=" + busy.isTerminated());
  }

  static void trySetter(String label, Runnable set) {
    try {
      set.run();
      line("poolSizeSetter", label, "accepted");
    } catch (Throwable t) {
      line("poolSizeSetter", label, thrown(t));
    }
  }

  // ThreadPoolExecutor's size setters on a pool of core 2, maximum 4: a maximum below the core
  // size, a maximum of 0, a core size above the maximum, a negative core size.
  static void poolSizeSetters() {
    ThreadPoolExecutor pool =
        new ThreadPoolExecutor(2, 4, 1L, TimeUnit.SECONDS, new LinkedBlockingQueue<>());
    trySetter("setMaximumPoolSize(1)-core-2", () -> pool.setMaximumPoolSize(1));
    trySetter("setMaximumPoolSize(0)", () -> pool.setMaximumPoolSize(0));
    trySetter("setCorePoolSize(5)-max-4", () -> pool.setCorePoolSize(5));
    trySetter("setCorePoolSize(-1)", () -> pool.setCorePoolSize(-1));
    pool.shutdown();
  }

  static void tryCase(String kind, String label, Runnable body) {
    try {
      body.run();
      line(kind, label, "accepted");
    } catch (Throwable t) {
      line(kind, label, thrown(t));
    }
  }

  // ThreadPoolExecutor's constructor refusing its arguments: a maximum below the core size, a
  // maximum of 0, a negative core size, a negative keep-alive time.
  static void poolConstructor() {
    tryCase("poolConstructor", "core-2-max-1",
        () -> new ThreadPoolExecutor(2, 1, 1L, TimeUnit.SECONDS, new LinkedBlockingQueue<>()));
    tryCase("poolConstructor", "core-0-max-0",
        () -> new ThreadPoolExecutor(0, 0, 1L, TimeUnit.SECONDS, new LinkedBlockingQueue<>()));
    tryCase("poolConstructor", "core-(-1)-max-4",
        () -> new ThreadPoolExecutor(-1, 4, 1L, TimeUnit.SECONDS, new LinkedBlockingQueue<>()));
    tryCase("poolConstructor", "keepAlive-(-1)",
        () -> new ThreadPoolExecutor(1, 1, -1L, TimeUnit.SECONDS, new LinkedBlockingQueue<>()));
  }

  // ForkJoinPool's rejection after shutdown, by execute and by submit.
  static void forkJoinRejection() throws Exception {
    ForkJoinPool pool = new ForkJoinPool(1);
    pool.shutdown();
    tryCase("forkJoinRejection", "execute-after-shutdown", () -> pool.execute(() -> {}));
    tryCase("forkJoinRejection", "submit-after-shutdown", () -> pool.submit(() -> {}));
    pool.awaitTermination(30, TimeUnit.SECONDS);
  }

  // ThreadLocalRandom's bound checks: nextInt with a bound of 0 and of -1; nextDouble with a
  // bound of 0.0, -1.0, positive infinity and NaN.
  static void threadLocalRandom() {
    ThreadLocalRandom r = ThreadLocalRandom.current();
    tryCase("threadLocalRandom", "nextInt(0)", () -> r.nextInt(0));
    tryCase("threadLocalRandom", "nextInt(-1)", () -> r.nextInt(-1));
    tryCase("threadLocalRandom", "nextDouble(0.0)", () -> r.nextDouble(0.0));
    tryCase("threadLocalRandom", "nextDouble(-1.0)", () -> r.nextDouble(-1.0));
    tryCase("threadLocalRandom", "nextDouble(Infinity)",
        () -> r.nextDouble(Double.POSITIVE_INFINITY));
    tryCase("threadLocalRandom", "nextDouble(NaN)", () -> r.nextDouble(Double.NaN));
  }

  // Guava's Futures.getDone on a SettableFuture that is not done, as the install base's
  // A-server.jar ships it.
  static void futuresGetDone() {
    SettableFuture<String> pending = SettableFuture.create();
    tryCase("futuresGetDone", "pending-SettableFuture", () -> {
      try {
        Futures.getDone(pending);
      } catch (ExecutionException e) {
        throw new IllegalStateException("not reached: the future has no outcome", e);
      }
    });
  }

  // Guava's ThreadFactoryBuilder.setNameFormat as the install base's A-server.jar ships it: the
  // names of three threads from a format with no conversion (AsynchronousTreeDeleter.java:63
  // passes "tree-deleter") and from a format with one %d. The threads are not started.
  static void threadFactoryNames() {
    for (String format : new String[] {"tree-deleter", "x %d"}) {
      ThreadFactory factory = new ThreadFactoryBuilder().setNameFormat(format).build();
      List<String> names = new ArrayList<>();
      for (int i = 0; i < 3; i++) {
        names.add(factory.newThread(() -> {}).getName());
      }
      line("threadFactoryNames", "format=[" + format + "]", "names=" + String.join(",", names));
    }
  }

  // Executors.newThreadPerTaskExecutor with a platform thread factory and with
  // Thread.ofVirtual().factory() (StarlarkBaseExternalContext.java:231-236 at the pin): a task
  // that waits on a latch and goes on waiting when interrupted; cancel(true), then shutdown();
  // isTerminated, awaitTermination(0) and awaitTermination(100 ms) while the task's body still
  // runs; then the latch is released, the body ends, and awaitTermination(30 s).
  static void threadPerTaskCancel() throws Exception {
    String[] labels = {"platform", "virtual"};
    ThreadFactory[] factories = {
      Thread.ofPlatform().daemon(true).factory(), Thread.ofVirtual().factory()
    };
    for (int i = 0; i < 2; i++) {
      ExecutorService executor = Executors.newThreadPerTaskExecutor(factories[i]);
      CountDownLatch started = new CountDownLatch(1);
      CountDownLatch release = new CountDownLatch(1);
      CountDownLatch ended = new CountDownLatch(1);
      Future<?> future = executor.submit(() -> {
        started.countDown();
        while (true) {
          try {
            release.await();
            break;
          } catch (InterruptedException e) {
            // Goes on waiting: the body ignores the cancellation's interrupt.
          }
        }
        ended.countDown();
      });
      started.await();
      boolean cancelled = future.cancel(true);
      executor.shutdown();
      boolean terminatedDuring = executor.isTerminated();
      boolean awaitZero = executor.awaitTermination(0, TimeUnit.SECONDS);
      boolean awaitShort = executor.awaitTermination(100, TimeUnit.MILLISECONDS);
      release.countDown();
      if (!ended.await(30, TimeUnit.SECONDS)) {
        throw new IllegalStateException("the task's body did not end");
      }
      boolean awaitAfter = executor.awaitTermination(30, TimeUnit.SECONDS);
      line("threadPerTaskCancel", labels[i], "cancel(true)=" + cancelled,
          "isDone=" + future.isDone(), "body-running:isTerminated=" + terminatedDuring,
          "awaitTermination(0)=" + awaitZero, "awaitTermination(100ms)=" + awaitShort,
          "body-ended:awaitTermination(30s)=" + awaitAfter);
    }
  }

  // Executors.newFixedThreadPool and AbstractExecutorService.invokeAll, as
  // FileSystemValueCheckerInferringAncestors.java:189-215 (a fixed pool, invokeAll of its leaves)
  // and FilesystemValueChecker.java:664-667 (a fixed pool with a Guava name format) use them:
  // cases C1-C7.

  /** A task with a fixed toString, so that a FutureTask's toString in a message is stable. */
  static <T> Callable<T> namedCallable(String name, Callable<T> body) {
    return new Callable<T>() {
      @Override
      public T call() throws Exception {
        return body.call();
      }

      @Override
      public String toString() {
        return name;
      }
    };
  }

  static String outcome(Future<?> f) {
    try {
      return "value=" + f.get();
    } catch (ExecutionException e) {
      return thrown(e) + "\tcause=" + thrown(e.getCause());
    } catch (Exception e) {
      return thrown(e);
    }
  }

  // C1: newFixedThreadPool(3): its class, sizes, keep-alive time, queue, and pool size before
  // any task and after invokeAll of three tasks.
  static void fixedThreadPoolShape() throws Exception {
    ThreadPoolExecutor pool = (ThreadPoolExecutor) Executors.newFixedThreadPool(3);
    String before = "poolSize-before=" + pool.getPoolSize();
    List<Callable<String>> tasks = new ArrayList<>();
    for (String s : new String[] {"a", "b", "c"}) {
      tasks.add(() -> s);
    }
    pool.invokeAll(tasks);
    line("r25.C1.fixedThreadPoolShape", "class=" + pool.getClass().getName(),
        "core=" + pool.getCorePoolSize(), "max=" + pool.getMaximumPoolSize(),
        "keepAlive(ns)=" + pool.getKeepAliveTime(TimeUnit.NANOSECONDS),
        "queue=" + pool.getQueue().getClass().getName(),
        "remainingCapacity=" + pool.getQueue().remainingCapacity(), before,
        "poolSize-after-invokeAll(3)=" + pool.getPoolSize());
    pool.shutdown();
  }

  // C2: invokeAll of three tasks returning "a", "b", "c" on newFixedThreadPool(2): the list's
  // size, each future's get in list order, and isDone of each on return.
  static void invokeAllValues() throws Exception {
    ExecutorService pool = Executors.newFixedThreadPool(2);
    List<Callable<String>> tasks = new ArrayList<>();
    for (String s : new String[] {"a", "b", "c"}) {
      tasks.add(() -> s);
    }
    List<Future<String>> futures = pool.invokeAll(tasks);
    List<String> done = new ArrayList<>();
    for (Future<String> f : futures) {
      done.add(String.valueOf(f.isDone()));
    }
    List<String> values = new ArrayList<>();
    for (Future<String> f : futures) {
      values.add(f.get());
    }
    line("r25.C2.invokeAllValues", "size=" + futures.size(),
        "isDone=" + String.join(",", done), "values=" + String.join(",", values));
    pool.shutdown();
  }

  // C3: invokeAll of three tasks on newFixedThreadPool(2) where the second throws
  // IllegalStateException("x"): invokeAll returns; each future's isDone, isCancelled and
  // outcome, in list order.
  static void invokeAllThrowingTask() throws Exception {
    ExecutorService pool = Executors.newFixedThreadPool(2);
    List<Callable<String>> tasks = new ArrayList<>();
    tasks.add(() -> "a");
    tasks.add(() -> {
      throw new IllegalStateException("x");
    });
    tasks.add(() -> "c");
    List<Future<String>> futures = pool.invokeAll(tasks);
    for (int i = 0; i < futures.size(); i++) {
      Future<String> f = futures.get(i);
      line("r25.C3.invokeAllThrowingTask", "index=" + i, "isDone=" + f.isDone(),
          "isCancelled=" + f.isCancelled(), outcome(f));
    }
    pool.shutdown();
  }

  // C4: on a pool built with newFixedThreadPool(1)'s arguments (Executors.java:89-91 at 25.0.2)
  // whose newTaskFor also records each future it makes, a thread calls invokeAll of two tasks:
  // the first waits on a latch, the second stays queued. The first task interrupts the caller
  // once the caller waits (its state WAITING). Recorded: what invokeAll threw; each future's
  // isCancelled and isDone; whether the first task's wait saw an interrupt; the caller's
  // interrupt flag after the catch; whether the second task ran.
  static void invokeAllInterrupted() throws Exception {
    List<Future<?>> made = new ArrayList<>();
    ThreadPoolExecutor pool =
        new ThreadPoolExecutor(1, 1, 0L, TimeUnit.MILLISECONDS, new LinkedBlockingQueue<Runnable>()) {
          @Override
          protected <T> java.util.concurrent.RunnableFuture<T> newTaskFor(Callable<T> callable) {
            java.util.concurrent.RunnableFuture<T> f = super.newTaskFor(callable);
            synchronized (made) {
              made.add(f);
            }
            return f;
          }
        };
    CountDownLatch release = new CountDownLatch(1);
    CountDownLatch firstEnded = new CountDownLatch(1);
    AtomicReference<String> firstSaw = new AtomicReference<>("none");
    AtomicReference<String> secondRan = new AtomicReference<>("false");
    AtomicReference<String> callerResult = new AtomicReference<>();
    AtomicReference<Thread> caller = new AtomicReference<>();
    Thread callerThread = new Thread(() -> {
      List<Callable<String>> tasks = new ArrayList<>();
      tasks.add(() -> {
        Thread c = caller.get();
        while (c.getState() != Thread.State.WAITING) {
          Thread.onSpinWait();
        }
        c.interrupt();
        try {
          release.await();
          firstSaw.set("released");
        } catch (InterruptedException e) {
          firstSaw.set("interrupted");
        }
        firstEnded.countDown();
        return "first";
      });
      tasks.add(() -> {
        secondRan.set("true");
        return "second";
      });
      try {
        pool.invokeAll(tasks);
        callerResult.set("returned");
      } catch (Throwable t) {
        callerResult.set(thrown(t) + "\tflag-after-catch="
            + Thread.currentThread().isInterrupted());
      }
    });
    caller.set(callerThread);
    callerThread.start();
    callerThread.join(30_000);
    if (callerThread.isAlive() || !firstEnded.await(30, TimeUnit.SECONDS)) {
      release.countDown();
      pool.shutdownNow();
      throw new IllegalStateException("C4 did not end");
    }
    List<String> states = new ArrayList<>();
    synchronized (made) {
      for (Future<?> f : made) {
        states.add("isCancelled=" + f.isCancelled() + "/isDone=" + f.isDone());
      }
    }
    line("r25.C4.invokeAllInterrupted", "invokeAll=" + callerResult.get(),
        "futures=" + String.join(",", states), "first-task-wait=" + firstSaw.get(),
        "second-ran=" + secondRan.get());
    pool.shutdownNow();
  }

  // C5: invokeAll of one task on newFixedThreadPool(1) after shutdown(): what it throws, and
  // whether the task ran.
  static void invokeAllAfterShutdown() throws Exception {
    ExecutorService pool = Executors.newFixedThreadPool(1);
    pool.shutdown();
    AtomicReference<String> ran = new AtomicReference<>("false");
    List<Callable<String>> tasks = new ArrayList<>();
    tasks.add(namedCallable("r25-task", () -> {
      ran.set("true");
      return "t";
    }));
    String result;
    try {
      pool.invokeAll(tasks);
      result = "returned";
    } catch (Throwable t) {
      result = thrown(t);
    }
    line("r25.C5.invokeAllAfterShutdown", result, "ran=" + ran.get());
  }

  // C6: newFixedThreadPool(0).
  static void fixedThreadPoolZero() {
    String result;
    try {
      Executors.newFixedThreadPool(0);
      result = "returned";
    } catch (Throwable t) {
      result = thrown(t);
    }
    line("r25.C6.fixedThreadPoolZero", result);
  }

  // C7: newFixedThreadPool(2, factory) with Guava's ThreadFactoryBuilder.setNameFormat("x %d")
  // (FilesystemValueChecker.java:665-667): the names of the threads running two tasks that wait
  // until both have started, in submission order.
  static void fixedThreadPoolFactoryNames() throws Exception {
    ThreadFactory factory = new ThreadFactoryBuilder().setNameFormat("x %d").build();
    ExecutorService pool = Executors.newFixedThreadPool(2, factory);
    CountDownLatch both = new CountDownLatch(2);
    String[] names = new String[2];
    List<Future<?>> futures = new ArrayList<>();
    for (int i = 0; i < 2; i++) {
      int index = i;
      futures.add(pool.submit(() -> {
        names[index] = Thread.currentThread().getName();
        both.countDown();
        try {
          both.await();
        } catch (InterruptedException e) {
          throw new IllegalStateException(e);
        }
      }));
    }
    for (Future<?> f : futures) {
      f.get(30, TimeUnit.SECONDS);
    }
    line("r25.C7.fixedThreadPoolFactoryNames", "names=" + names[0] + "," + names[1]);
    pool.shutdown();
  }

  // Executors.newThreadPerTaskExecutor (platform and virtual threads), a task cancelled with
  // cancel(true) before its thread reaches the future's run, as
  // StarlarkBaseExternalContext.java:626 can cancel right after the submit: the factory's thread
  // waits on a gate before it calls the runnable it was given, the test cancels, then opens the
  // gate. Recorded: cancel's result; whether the factory's thread saw an interrupt while it
  // waited at the gate; whether the body ran, and whether its thread was interrupted then;
  // isCancelled; awaitTermination(30 s) after shutdown.
  static void threadPerTaskCancelBeforeRun() throws Exception {
    String[] labels = {"platform", "virtual"};
    ThreadFactory[] bases = {
      Thread.ofPlatform().daemon(true).factory(), Thread.ofVirtual().factory()
    };
    for (int i = 0; i < 2; i++) {
      ThreadFactory base = bases[i];
      CountDownLatch gate = new CountDownLatch(1);
      CountDownLatch threadDone = new CountDownLatch(1);
      AtomicReference<String> gateSaw = new AtomicReference<>("none");
      AtomicReference<String> body = new AtomicReference<>("not-run");
      ThreadFactory gated = r -> base.newThread(() -> {
        boolean interrupted = false;
        while (true) {
          try {
            gate.await();
            break;
          } catch (InterruptedException e) {
            interrupted = true;
          }
        }
        gateSaw.set(interrupted ? "interrupted" : "not-interrupted");
        if (interrupted) {
          Thread.currentThread().interrupt();
        }
        try {
          r.run();
        } finally {
          threadDone.countDown();
        }
      });
      ExecutorService executor = Executors.newThreadPerTaskExecutor(gated);
      Future<?> future = executor.submit(() -> {
        body.set("ran:interrupted=" + Thread.currentThread().isInterrupted());
      });
      boolean cancelled = future.cancel(true);
      gate.countDown();
      if (!threadDone.await(30, TimeUnit.SECONDS)) {
        throw new IllegalStateException("N-3: the task's thread did not end");
      }
      executor.shutdown();
      boolean terminated = executor.awaitTermination(30, TimeUnit.SECONDS);
      line("recheck61.N3.threadPerTaskCancelBeforeRun", labels[i], "cancel(true)=" + cancelled,
          "gate-wait=" + gateSaw.get(), "body=" + body.get(),
          "isCancelled=" + future.isCancelled(), "awaitTermination(30s)=" + terminated);
    }
  }

  public static void main(String[] args) throws Exception {
    line("java.version", System.getProperty("java.version"));
    allowCoreThreadTimeOut();
    abortPolicy();
    synchronousQueue();
    leftoverInterrupt("namedForkJoinPool(2)", ConcurrentRecord::namedForkJoinPool,
        "submitted-by-task-1", "forked-by-task-1", "submitted-when-parked");
    leftoverInterrupt("newSingleThreadExecutor", ConcurrentRecord::singleThreadExecutor,
        "submitted-by-task-1", "submitted-when-parked");
    directExecutorService();
    poolSizeSetters();
    poolConstructor();
    forkJoinRejection();
    threadLocalRandom();
    futuresGetDone();
    threadFactoryNames();
    threadPerTaskCancel();
    fixedThreadPoolShape();
    invokeAllValues();
    invokeAllThrowingTask();
    invokeAllInterrupted();
    invokeAllAfterShutdown();
    fixedThreadPoolZero();
    fixedThreadPoolFactoryNames();
    threadPerTaskCancelBeforeRun();
  }
}
