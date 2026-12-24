//! Tests of `ThreadLocalRandom` (thread_local_random.rs). Bazel's tree has no test of this JDK
//! class, hence the `blaze_only_` names. No test compares a drawn value with Java's: no value of
//! this generator is reproducible, in Java either. The refusals' texts come from the record
//! ~/.cache/blaze/work/i3/java-concurrent-record/record-misc.txt (sha256 05dee4da…,
//! scripts/java-concurrent-record), by line.

use super::thread_local_random::ThreadLocalRandom;

fn panic_text(f: impl FnOnce()) -> String {
    let payload =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).expect_err("the call throws");
    crate::uncaught_exception::panic_message(&*payload)
}

/// Random.java:549-563: `nextInt(bound)` stays in `[0, bound)`, for a power of two, for other
/// bounds and for a bound of 1, and reaches every value of a small bound. Not oracle-checked.
#[test]
fn blaze_only_next_int_stays_below_its_bound() {
    let r = ThreadLocalRandom::current();
    for bound in [1, 2, 3, 7, 8, 10, 1000, 1 << 20, i32::MAX] {
        for _ in 0..1000 {
            let v = r.next_int(bound);
            assert!((0..bound).contains(&v), "{v} not in [0, {bound})");
        }
    }
    let mut seen = [false; 5];
    for _ in 0..10_000 {
        seen[r.next_int(5) as usize] = true;
    }
    assert_eq!(seen, [true; 5]);
}

/// RandomGenerator.java:757-760 with RandomSupport.java:639-645: `nextDouble(bound)` stays in
/// `[0, bound)`, also for the smallest positive bound. Not oracle-checked.
#[test]
fn blaze_only_next_double_stays_below_its_bound() {
    let r = ThreadLocalRandom::current();
    for bound in [2.0, 1.0, 1e-300, f64::MIN_POSITIVE, 5e-324, f64::MAX] {
        for _ in 0..1000 {
            let v = r.next_double(bound);
            assert!((0.0..bound).contains(&v), "{v} not in [0, {bound})");
        }
    }
}

/// Random.java:549-551 and RandomSupport.java:114-118: a bound of 0 or below refuses
/// `nextInt`; a bound of 0, below 0, infinite or NaN refuses `nextDouble`, with the JDK's texts
/// (record-misc.txt lines 29-34).
#[test]
fn blaze_only_bounds_are_refused_with_the_jdks_messages() {
    let r = ThreadLocalRandom::current();
    for bound in [0, -1] {
        assert_eq!(
            panic_text(|| {
                r.next_int(bound);
            }),
            "IllegalArgumentException: bound must be positive"
        );
    }
    for bound in [0.0, -1.0, f64::INFINITY, f64::NAN] {
        assert_eq!(
            panic_text(|| {
                r.next_double(bound);
            }),
            "IllegalArgumentException: bound must be finite and positive"
        );
    }
}

/// ThreadLocalRandom.java:161-163 with :218-222: each thread starts from its own seed, drawn
/// from the seeder, and a draw moves only the calling thread's seed. Not oracle-checked.
#[test]
fn blaze_only_two_threads_do_not_share_a_seed() {
    let r = ThreadLocalRandom::current();
    r.next_int(10);
    let mine = r.current_seed();
    let other = std::thread::spawn(|| {
        let r = ThreadLocalRandom::current();
        r.next_int(10);
        r.current_seed()
    })
    .join()
    .unwrap();
    assert_ne!(mine, other);
    assert_eq!(
        r.current_seed(),
        mine,
        "the other thread's draw left this seed alone"
    );
    r.next_int(10);
    assert_ne!(r.current_seed(), mine, "a draw moves the seed");
}
