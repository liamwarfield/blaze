//! `java.util.Random` (the seeded 48-bit linear congruential generator) and
//! `Collections.shuffle(List, Random)`, giving the same values as the JDK for the same seed.
//!
//! Expected values: `tests/data/java_random/expected.txt`, recorded on the oracle's embedded JDK
//! by `scripts/java-random/record`. The unseeded constructor seeds from the clock, so no record
//! can check what it draws.

use std::sync::atomic::{AtomicI64, Ordering};

// Java (JDK): java/util/Random.java:298 Random.multiplier
const MULTIPLIER: i64 = 0x5DEE_CE66D;
// Java (JDK): java/util/Random.java:299 Random.addend
const ADDEND: i64 = 0xB;
// Java (JDK): java/util/Random.java:300 Random.mask
const MASK: i64 = (1_i64 << 48) - 1;
// Java (JDK): java/util/Random.java:302 Random.DOUBLE_UNIT
const DOUBLE_UNIT: f64 = 1.0 / (1_u64 << 53) as f64;
// Java (JDK): java/util/Random.java:329 Random.seedUniquifier
static SEED_UNIQUIFIER: AtomicI64 = AtomicI64::new(8_682_522_807_148_012);

/// Steps the process-wide uniquifier by one multiplication and returns the new value; a lost
/// race retries.
// Java (JDK): java/util/Random.java:318 Random.seedUniquifier
fn seed_uniquifier() -> i64 {
    loop {
        let current = SEED_UNIQUIFIER.load(Ordering::SeqCst);
        let next = current.wrapping_mul(1_181_783_497_276_652_981);
        if SEED_UNIQUIFIER
            .compare_exchange(current, next, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            return next;
        }
    }
}

/// A seeded `java.util.Random`. Every method takes `&self`: the state is one atomic word that
/// each draw advances with a compare-and-set loop, so one instance may be shared between threads
/// as the Java object is.
// Java (JDK): java/util/Random.java:78 Random
#[derive(Debug)]
pub struct Random {
    // Java (JDK): java/util/Random.java:295 Random.seed
    seed: AtomicI64,
}

impl Random {
    /// `new Random()`: seeded from the uniquifier and the monotonic clock.
    // Java (JDK): java/util/Random.java:310 Random.<init>
    pub fn new_unseeded() -> Random {
        Random::new(seed_uniquifier() ^ crate::concurrent::thread_local_random::nano_time())
    }

    /// `new Random(seed)`.
    // Java (JDK): java/util/Random.java:347 Random.<init>
    pub fn new(seed: i64) -> Random {
        Random {
            seed: AtomicI64::new(initial_scramble(seed)),
        }
    }

    /// `setSeed(seed)`: the state becomes what `new Random(seed)` starts with.
    // Java (JDK): java/util/Random.java:397 Random.setSeed
    pub fn set_seed(&self, seed: i64) {
        self.seed.store(initial_scramble(seed), Ordering::SeqCst);
    }

    /// `next(bits)` (protected in Java): advances the state once and returns its top `bits` bits
    /// (1 to 32) as an `int`.
    // Java (JDK): java/util/Random.java:432 Random.next
    pub fn next(&self, bits: u32) -> i32 {
        debug_assert!((1..=32).contains(&bits));
        let mut old_seed = self.seed.load(Ordering::SeqCst);
        loop {
            let next_seed = old_seed.wrapping_mul(MULTIPLIER).wrapping_add(ADDEND) & MASK;
            match self.seed.compare_exchange_weak(
                old_seed,
                next_seed,
                Ordering::SeqCst,
                Ordering::SeqCst,
            ) {
                Ok(_) => return ((next_seed as u64) >> (48 - bits)) as i32,
                Err(current) => old_seed = current,
            }
        }
    }

    /// `nextBytes(bytes)`: fills the slice from successive `nextInt()` values, four bytes per
    /// value, low byte first; a value's unused bytes at the end are dropped.
    // Java (JDK): java/util/Random.java:462 Random.nextBytes
    pub fn next_bytes(&self, bytes: &mut [u8]) {
        for chunk in bytes.chunks_mut(4) {
            let mut rnd = self.next_int();
            for b in chunk {
                *b = rnd as u8;
                rnd >>= 8;
            }
        }
    }

    /// `nextInt()`: a value over the whole `int` range.
    // Java (JDK): java/util/Random.java:488 Random.nextInt
    pub fn next_int(&self) -> i32 {
        self.next(32)
    }

    /// `nextInt(bound)`: a draw from zero up to, not including, `bound` (the body is
    /// [`random_next_int_bound`], which `ThreadLocalRandom` shares).
    pub fn next_int_bound(&self, bound: i32) -> i32 {
        random_next_int_bound(self, bound)
    }

    /// `nextLong()`: a 32-bit draw shifted into the upper half, plus a second 32-bit draw taken
    /// as a signed value (a negative second draw lowers the upper half by one).
    // Java (JDK): java/util/Random.java:584 Random.nextLong
    pub fn next_long(&self) -> i64 {
        let high = i64::from(self.next(32));
        let low = i64::from(self.next(32));
        (high << 32).wrapping_add(low)
    }

    /// `nextDouble()`: a draw in `[0, 1)` (the body is [`random_next_double`], which
    /// `ThreadLocalRandom` shares).
    pub fn next_double(&self) -> f64 {
        random_next_double(self)
    }

    /// `nextBoolean()`: one bit of one draw.
    // Java (JDK): java/util/Random.java:610 Random.nextBoolean
    pub fn next_boolean(&self) -> bool {
        self.next(1) != 0
    }
}

// Java (JDK): java/util/Random.java:357 Random.initialScramble
fn initial_scramble(seed: i64) -> i64 {
    (seed ^ MULTIPLIER) & MASK
}

/// What `Random`'s inherited methods draw from: `next(bits)`. Java's `ThreadLocalRandom` is a
/// `Random` that overrides `next` and inherits `nextInt(bound)` and `nextDouble()`; here both
/// generators give `next` through this trait and share the one body of each method below.
pub trait NextBits {
    /// `next(bits)`: an `int` whose low `bits` bits (1 to 32) are drawn.
    fn next(&self, bits: u32) -> i32;
}

impl NextBits for Random {
    fn next(&self, bits: u32) -> i32 {
        Random::next(self, bits)
    }
}

/// `nextInt(bound)` over `generator`'s `next`: a draw from zero up to, not including, `bound`.
/// When `bound` has a single bit set the result is the top bits of one 31-bit draw; otherwise it
/// draws again while the candidate falls in the incomplete last block of the 31-bit range. A
/// bound that is not positive panics with the JDK's exception (text from the record).
// Java (JDK): java/util/Random.java:549 Random.nextInt
pub fn random_next_int_bound<G: NextBits + ?Sized>(generator: &G, bound: i32) -> i32 {
    if bound <= 0 {
        // Record: crates/blaze_util/tests/data/java_random/expected.txt (badBound rows,
        // scripts/java-random/record).
        panic!("IllegalArgumentException: bound must be positive");
    }
    let mut r = generator.next(31);
    let m = bound - 1;
    if bound & m == 0 {
        r = ((bound as i64 * r as i64) >> 31) as i32;
    } else {
        let mut u = r;
        loop {
            r = u % bound;
            if u.wrapping_sub(r).wrapping_add(m) >= 0 {
                break;
            }
            u = generator.next(31);
        }
    }
    r
}

/// `nextDouble()` over `generator`'s `next`: 53 bits, 26 from one draw above 27 from the next,
/// times 2^-53, so the result lies in `[0, 1)`.
// Java (JDK): java/util/Random.java:691 Random.nextDouble
pub fn random_next_double<G: NextBits + ?Sized>(generator: &G) -> f64 {
    let high = i64::from(generator.next(26));
    let low = i64::from(generator.next(27));
    ((high << 27) + low) as f64 * DOUBLE_UNIT
}

/// `Collections.shuffle(list, rnd)`: from the last position down to the second, swaps each
/// element with one at a position drawn by `rnd.nextInt(i)` over the positions up to it. The
/// JDK copies a large list without random access into an array first and shuffles that; the
/// order of draws and swaps, and so the result, is the same.
// Java (JDK): java/util/Collections.java:453 Collections.shuffle
// Java (JDK): java/util/Collections.java:482 Collections.shuffle
pub fn shuffle<T>(list: &mut [T], rnd: &Random) {
    let size = list.len();
    assert!(
        size <= i32::MAX as usize,
        "a Java list holds at most Integer.MAX_VALUE elements"
    );
    for i in (2..=size).rev() {
        // Java (JDK): java/util/Collections.java:520 Collections.swap
        list.swap(i - 1, rnd.next_int_bound(i as i32) as usize);
    }
}
