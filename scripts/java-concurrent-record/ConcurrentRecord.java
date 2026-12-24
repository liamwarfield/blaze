// Prints what the JDK it runs on does in a few java.util.concurrent cases, as expected values
// for crates/blaze_util/src/concurrent (thread_pool_executor.rs, synchronous_queue.rs,
// fork_join_pool.rs). See
// `record help`. One line per case, tab-separated, the first cell naming the case. In a
// message a backslash is doubled and a line break is written as \n; an identity hash after an
// '@' is written as @HASH.
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.ForkJoinPool;
import java.util.concurrent.ForkJoinTask;
import java.util.concurrent.ForkJoinWorkerThread;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.RejectedExecutionException;
import java.util.concurrent.SynchronousQueue;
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

  public static void main(String[] args) throws Exception {
    line("java.version", System.getProperty("java.version"));
    allowCoreThreadTimeOut();
    abortPolicy();
    synchronousQueue();
    leftoverInterrupt("namedForkJoinPool(2)", ConcurrentRecord::namedForkJoinPool,
        "submitted-by-task-1", "forked-by-task-1", "submitted-when-parked");
    leftoverInterrupt("newSingleThreadExecutor", ConcurrentRecord::singleThreadExecutor,
        "submitted-by-task-1", "submitted-when-parked");
  }
}
