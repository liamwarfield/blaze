//! `java.time.Duration`: a signed amount of time, seconds plus a nanosecond adjustment in
//! `0..1_000_000_000`. `std::time::Duration` cannot be negative; Java's can, and Bazel carries
//! negative values (a negative `timeout` execution requirement, a negative
//! `--local_termination_grace_seconds`) to the tools it runs.

use std::cmp::Ordering;
use std::time::Duration;

const NANOS_PER_SECOND: i64 = 1_000_000_000;
const NANOS_PER_MILLI: i64 = 1_000_000;

/// `java.time.Duration`.
// Java (JDK): java/time/Duration.java Duration
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct JavaDuration {
    seconds: i64,
    /// `0..1_000_000_000`.
    nanos: i32,
}

impl JavaDuration {
    /// `Duration.ZERO`.
    pub const ZERO: JavaDuration = JavaDuration {
        seconds: 0,
        nanos: 0,
    };

    /// `Duration.ofSeconds(seconds)`.
    // Java (JDK): java/time/Duration.java Duration.ofSeconds(long)
    pub fn of_seconds(seconds: i64) -> JavaDuration {
        JavaDuration { seconds, nanos: 0 }
    }

    /// `Duration.ofSeconds(seconds, nanoAdjustment)`: the adjustment's whole seconds
    /// (`Math.floorDiv`) are added to `seconds` (`Math.addExact`: `ArithmeticException` on
    /// overflow) and the rest (`Math.floorMod`) is the nanosecond part, in `0..1_000_000_000`.
    // Java (JDK): java/time/Duration.java:248 Duration.ofSeconds(long, long)
    pub fn of_seconds_adjusted(seconds: i64, nano_adjustment: i64) -> JavaDuration {
        let secs = seconds
            .checked_add(nano_adjustment.div_euclid(NANOS_PER_SECOND))
            .expect("ArithmeticException: long overflow");
        let nos = nano_adjustment.rem_euclid(NANOS_PER_SECOND) as i32;
        JavaDuration {
            seconds: secs,
            nanos: nos,
        }
    }

    /// `Duration.ofMillis(millis)`.
    // Java (JDK): java/time/Duration.java Duration.ofMillis
    pub fn of_millis(millis: i64) -> JavaDuration {
        JavaDuration {
            seconds: millis.div_euclid(1000),
            nanos: (millis.rem_euclid(1000) * NANOS_PER_MILLI) as i32,
        }
    }

    /// The (non-negative) `std::time::Duration` as a Java `Duration`.
    pub fn from_std(d: Duration) -> JavaDuration {
        JavaDuration {
            seconds: i64::try_from(d.as_secs()).expect("ArithmeticException: long overflow"),
            nanos: d.subsec_nanos() as i32,
        }
    }

    /// The `std::time::Duration` of a non-negative duration; `None` for a negative one.
    pub fn to_std(self) -> Option<Duration> {
        u64::try_from(self.seconds)
            .ok()
            .map(|s| Duration::new(s, self.nanos as u32))
    }

    /// `isZero()`.
    pub fn is_zero(self) -> bool {
        self.seconds == 0 && self.nanos == 0
    }

    /// `isNegative()`.
    pub fn is_negative(self) -> bool {
        self.seconds < 0
    }

    /// `getSeconds()` / `toSeconds()`: the seconds part (rounded towards negative infinity).
    pub fn to_seconds(self) -> i64 {
        self.seconds
    }

    /// `getNano()`.
    pub fn get_nano(self) -> i32 {
        self.nanos
    }

    /// `toMillis()`, failing as `ArithmeticException` on overflow.
    // Java (JDK): java/time/Duration.java Duration.toMillis
    pub fn to_millis(self) -> i64 {
        let mut temp_seconds = self.seconds;
        let mut temp_nanos = self.nanos as i64;
        if temp_seconds < 0 {
            // change the seconds and nano value to handle Long.MIN_VALUE case
            temp_seconds += 1;
            temp_nanos -= NANOS_PER_SECOND;
        }
        temp_seconds
            .checked_mul(1000)
            .and_then(|m| m.checked_add(temp_nanos / NANOS_PER_MILLI))
            .expect("ArithmeticException: long overflow")
    }
}

impl PartialOrd for JavaDuration {
    fn partial_cmp(&self, other: &JavaDuration) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for JavaDuration {
    /// `compareTo(other)`: by seconds, then by nanos.
    fn cmp(&self, other: &JavaDuration) -> Ordering {
        self.seconds
            .cmp(&other.seconds)
            .then(self.nanos.cmp(&other.nanos))
    }
}

impl From<Duration> for JavaDuration {
    fn from(d: Duration) -> JavaDuration {
        JavaDuration::from_std(d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `Duration.ofSeconds(s, n)` then `getSeconds()`, `getNano()`, `toMillis()`, as JDK 25.0.2
    /// prints them (`~/.cache/blaze/work/debugger-fix/duration/Dur.java`): carrying and negative
    /// adjustments, and the overflows.
    #[test]
    fn of_seconds_adjusted_as_the_jdk() {
        let rows: &[(i64, i64, i64, i32, Option<i64>)] = &[
            (3, 1, 3, 1, Some(3000)),
            (3, 999_999_999, 3, 999_999_999, Some(3999)),
            (3, 1_000_000_000, 4, 0, Some(4000)),
            (3, 2_500_000_000, 5, 500_000_000, Some(5500)),
            (3, -1, 2, 999_999_999, Some(2999)),
            (0, -1, -1, 999_999_999, Some(0)),
            (-3, -1_500_000_000, -5, 500_000_000, Some(-4500)),
            (-1, 999_999_999, -1, 999_999_999, Some(0)),
            (0, -1000, -1, 999_999_000, Some(0)),
            (-2, 500_000_000, -2, 500_000_000, Some(-1500)),
            (5, -5_000_000_001, -1, 999_999_999, Some(0)),
            (i64::MAX, 999_999_999, i64::MAX, 999_999_999, None),
            (i64::MIN, 0, i64::MIN, 0, None),
            (
                0,
                i64::MIN,
                -9_223_372_037,
                145_224_192,
                Some(-9_223_372_036_854),
            ),
            (
                0,
                i64::MAX,
                9_223_372_036,
                854_775_807,
                Some(9_223_372_036_854),
            ),
        ];
        for &(s, n, seconds, nano, millis) in rows {
            let d = JavaDuration::of_seconds_adjusted(s, n);
            assert_eq!((d.to_seconds(), d.get_nano()), (seconds, nano), "{s} {n}");
            let got = std::panic::catch_unwind(|| d.to_millis()).ok();
            assert_eq!(got, millis, "{s} {n}");
        }
        // ArithmeticException: long overflow.
        for (s, n) in [(i64::MAX, 1_000_000_000), (i64::MIN, -1)] {
            assert!(std::panic::catch_unwind(|| JavaDuration::of_seconds_adjusted(s, n)).is_err());
        }
    }

    #[test]
    fn negative_millis_round_trip() {
        let d = JavaDuration::of_millis(-1500);
        assert_eq!(d.to_seconds(), -2);
        assert_eq!(d.get_nano(), 500_000_000);
        assert_eq!(d.to_millis(), -1500);
        assert!(d.is_negative());
        assert!(!d.is_zero());
    }

    #[test]
    fn seconds() {
        let d = JavaDuration::of_seconds(-1);
        assert_eq!(d.to_seconds(), -1);
        assert_eq!(d.to_millis(), -1000);
        assert_eq!(d.to_std(), None);
        assert_eq!(
            JavaDuration::of_seconds(3).to_std(),
            Some(Duration::from_secs(3))
        );
        assert!(JavaDuration::of_seconds(-1) < JavaDuration::ZERO);
        assert!(JavaDuration::ZERO.is_zero());
    }
}
