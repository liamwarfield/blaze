//! A port of `java.util.concurrent.ThreadLocalRandom`, as far as Bazel draws from it:
//! `ThreadLocalRandom.current().nextInt(bound)` (WorkStealingThreadPoolExecutor.java:216, :323;
//! FilesystemValueChecker.java:309) and `.nextDouble(bound)` (RemoteRetrier.java:162).
//!
//! PORT: JDK class `ThreadLocalRandom`, from the JDK 25.0.1 source lines each comment names
//! (src.zip: java/util/concurrent/ThreadLocalRandom.java, java/util/Random.java,
//! jdk/internal/util/random/RandomSupport.java). Each thread keeps its own seed, set at its first
//! draw from a process-wide seeder; each draw moves the seed by an odd step that depends on the
//! thread's id and mixes it into the value. The values cannot be reproduced, in Java either (the
//! seeder starts from the clock), so no record holds them; the texts of the argument checks come
//! from the record ~/.cache/blaze/work/i3/java-concurrent-record/record-misc.txt (sha256 05dee4da…,
//! scripts/java-concurrent-record), as each names.
//!
//! Left out: the probe (`getProbe`, `advanceProbe` and the probe part of the thread's first use),
//! which stripes counters and gives no value; the draws no Bazel code makes (`nextLong`,
//! `nextFloat`, `nextGaussian`, `nextInt()` and `nextDouble()` as public calls, the ranges with an
//! origin, the streams); `setSeed`, which Java refuses.
//! Also left out: the seeder's other start, taken when the JVM property
//! `java.util.secureRandomSeed` is set (ThreadLocalRandom.java:83, :415). Bazel's source never
//! names the property (no hit in its *.java, *.cc, *.h, *.sh or *.bzl files at the pin), so it can
//! come only from a JVM flag of the host, and no value of the generator is reproducible either
//! way.

use std::cell::Cell;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};

use crate::java_random::{NextBits, random_next_double, random_next_int_bound};

/// The seed of a new thread is drawn from this, moved by `SEEDER_INCREMENT` per thread; it
/// starts from the wall clock and the monotonic clock.
// Java (JDK 25.0.1): java.base java/util/concurrent/ThreadLocalRandom.java:388 ThreadLocalRandom.seeder
static SEEDER: LazyLock<AtomicI64> = LazyLock::new(|| {
    AtomicI64::new(mix_murmur64(current_time_millis()) ^ mix_murmur64(nano_time()))
});

// Java (JDK 25.0.1): java.base java/util/concurrent/ThreadLocalRandom.java:364 ThreadLocalRandom.SEEDER_INCREMENT
const SEEDER_INCREMENT: i64 = 0xbb67ae8584caa73b_u64 as i64;

// Java (JDK 25.0.1): java.base java/util/concurrent/ThreadLocalRandom.java:354 ThreadLocalRandom.GOLDEN_GAMMA
const GOLDEN_GAMMA: i64 = 0x9e3779b97f4a7c15_u64 as i64;

/// `Thread.threadId()`, as the seed step uses it.
// PORT: Java steps a thread's seed by its `Thread.threadId()`, a number the JVM gives each thread
// it makes from one count; Blaze has no such number, so each thread gets one from this count at
// its first draw. The values differ from any JVM's, as they differ from one JVM run to the next:
// no value of this generator is reproducible in Java either (the seeder starts from the clock).
static NEXT_THREAD_ID: AtomicU64 = AtomicU64::new(1);

/// The thread's seed and id, once its first draw has set them (`localInit`).
struct ThreadSeed {
    seed: Cell<i64>,
    thread_id: i64,
}

thread_local! {
    static THREAD_SEED: ThreadSeed = local_init();
}

/// `System.currentTimeMillis()`.
fn current_time_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// `System.nanoTime()`, ported here as `CLOCK_MONOTONIC`, whose origin is arbitrary as Java's is.
/// The one port of it: other crates call this one (`JavaClock.nanoTime`, JavaClock.java:31).
pub fn nano_time() -> i64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `ts` is a valid timespec for the call to write.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    (ts.tv_sec as i64)
        .wrapping_mul(1_000_000_000)
        .wrapping_add(ts.tv_nsec as i64)
}

// Java (JDK 25.0.1): java.base jdk/internal/util/random/RandomSupport.java:793 RandomSupport.mixMurmur64
fn mix_murmur64(z: i64) -> i64 {
    let mut z = z as u64;
    z = (z ^ (z >> 33)).wrapping_mul(0xff51afd7ed558ccd);
    z = (z ^ (z >> 33)).wrapping_mul(0xc4ceb9fe1a85ec53);
    (z ^ (z >> 33)) as i64
}

// Java (JDK 25.0.1): java.base java/util/concurrent/ThreadLocalRandom.java:138 ThreadLocalRandom.mix32
fn mix32(z: i64) -> i32 {
    let mut z = z as u64;
    z = (z ^ (z >> 33)).wrapping_mul(0xff51afd7ed558ccd);
    ((z ^ (z >> 33)).wrapping_mul(0xc4ceb9fe1a85ec53) >> 32) as i32
}

/// The thread's first use: its seed from the seeder, and its id.
// Java (JDK 25.0.1): java.base java/util/concurrent/ThreadLocalRandom.java:161 ThreadLocalRandom.localInit
fn local_init() -> ThreadSeed {
    ThreadSeed {
        seed: Cell::new(mix_murmur64(
            SEEDER.fetch_add(SEEDER_INCREMENT, Ordering::SeqCst),
        )),
        thread_id: NEXT_THREAD_ID.fetch_add(1, Ordering::SeqCst) as i64,
    }
}

/// `ThreadLocalRandom.current()`: the draws below use the calling thread's seed.
// PORT: JDK class ThreadLocalRandom, from the JDK 25.0.1 source lines its methods name
#[derive(Clone, Copy, Debug, Default)]
pub struct ThreadLocalRandom;

impl ThreadLocalRandom {
    /// `ThreadLocalRandom.current()`.
    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadLocalRandom.java:185 ThreadLocalRandom.current
    pub fn current() -> ThreadLocalRandom {
        ThreadLocalRandom
    }

    /// The calling thread's seed now, for the tests.
    #[cfg(test)]
    pub(super) fn current_seed(self) -> i64 {
        THREAD_SEED.with(|t| t.seed.get())
    }

    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadLocalRandom.java:218 ThreadLocalRandom.nextSeed
    fn next_seed(self) -> i64 {
        THREAD_SEED.with(|t| {
            let r = t
                .seed
                .get()
                .wrapping_add(t.thread_id << 1)
                .wrapping_add(GOLDEN_GAMMA);
            t.seed.set(r);
            r
        })
    }

    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadLocalRandom.java:454 ThreadLocalRandom.nextInt
    fn next_int_unbounded(self) -> i32 {
        mix32(self.next_seed())
    }

    /// `nextInt(bound)`: a value in `[0, bound)`, by the rule of `Random.nextInt(bound)`
    /// (Random.java:549), whose one port is [`random_next_int_bound`]; a bound that is not
    /// positive is refused there, with the text of record-misc.txt lines 29-30 (sha256 05dee4da…).
    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadLocalRandom.java:463 ThreadLocalRandom.nextInt
    pub fn next_int(self, bound: i32) -> i32 {
        random_next_int_bound(&self, bound)
    }

    /// `nextDouble()` as the bounded draw uses it: `Random.nextDouble` (Random.java:691), whose
    /// one port is [`random_next_double`], over this generator's `next`.
    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadLocalRandom.java:538 ThreadLocalRandom.nextDouble
    fn next_double_unbounded(self) -> f64 {
        random_next_double(&self)
    }

    /// `nextDouble(bound)`: a value in `[0, bound)` for a finite positive bound.
    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadLocalRandom.java:548 ThreadLocalRandom.nextDouble
    // Java (JDK 25.0.1): java.base java/util/random/RandomGenerator.java:757 RandomGenerator.nextDouble
    // Java (JDK 25.0.1): java.base jdk/internal/util/random/RandomSupport.java:114 RandomSupport.checkBound
    // Java (JDK 25.0.1): java.base jdk/internal/util/random/RandomSupport.java:639 RandomSupport.boundedNextDouble
    pub fn next_double(self, bound: f64) -> f64 {
        // The message is the JDK's (record-misc.txt, sha256 05dee4da…, lines 31-34); NaN and
        // infinity fail the check too.
        crate::check_argument!(
            0.0 < bound && bound < f64::INFINITY,
            "bound must be finite and positive"
        );
        let r = self.next_double_unbounded() * bound;
        if r >= bound {
            // `Math.nextDown(bound)`, for a finite positive bound.
            f64::from_bits(bound.to_bits() - 1)
        } else {
            r
        }
    }
}

impl NextBits for ThreadLocalRandom {
    /// `next(bits)`: the top `bits` bits of one `nextInt()`.
    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadLocalRandom.java:234 ThreadLocalRandom.next
    fn next(&self, bits: u32) -> i32 {
        ((self.next_int_unbounded() as u32) >> (32 - bits)) as i32
    }
}
