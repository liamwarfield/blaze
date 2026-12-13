//! Test support ported from Bazel's `src/test/java/com/google/devtools/build/lib/testutil`.
//!
//! These types are test code at the pin; they live here (not under a crate's `tests/`) so that
//! the tests of several crates can share them, as Java's test packages do.

use std::sync::atomic::{AtomicI64, Ordering};

use crate::java_duration::JavaDuration;
use crate::profiler::Clock;

/// A fake clock for testing.
// Java: src/test/java/com/google/devtools/build/lib/testutil/ManualClock.java:26 ManualClock
#[derive(Debug, Default)]
pub struct ManualClock {
    current_time_millis: AtomicI64,
}

impl ManualClock {
    pub fn new() -> ManualClock {
        ManualClock::default()
    }

    // Java: src/test/java/com/google/devtools/build/lib/testutil/ManualClock.java:45 ManualClock.advanceMillis
    pub fn advance_millis(&self, time: i64) -> i64 {
        self.current_time_millis.fetch_add(time, Ordering::SeqCst) + time
    }

    // Java: src/test/java/com/google/devtools/build/lib/testutil/ManualClock.java:50 ManualClock.advance
    pub fn advance(&self, duration: JavaDuration) -> i64 {
        self.advance_millis(duration.to_millis())
    }
}

impl Clock for ManualClock {
    // Java: src/test/java/com/google/devtools/build/lib/testutil/ManualClock.java:30 ManualClock.currentTimeMillis
    fn current_time_millis(&self) -> i64 {
        self.current_time_millis.load(Ordering::SeqCst)
    }

    /// Nano time should not be confused with wall time. Nano time is only meant to compute time
    /// differences. Because of this, the time returned is shifted by 1000s, to test that the
    /// users of this class do not rely on `nano_time == current_time_millis`.
    // Java: src/test/java/com/google/devtools/build/lib/testutil/ManualClock.java:40 ManualClock.nanoTime
    fn nano_time(&self) -> i64 {
        self.current_time_millis.load(Ordering::SeqCst) * 1_000_000 + 1000 * 1_000_000_000
    }
}

#[cfg(test)]
mod tests {
    // Bazel has no JUnit class for ManualClock; these follow its methods.
    use super::*;

    #[test]
    fn advance_returns_the_new_time_and_nano_time_is_shifted_by_1000_seconds() {
        let clock = ManualClock::new();
        assert_eq!(clock.current_time_millis(), 0);
        assert_eq!(clock.nano_time(), 1_000_000_000_000);
        assert_eq!(clock.advance_millis(5), 5);
        assert_eq!(clock.advance(JavaDuration::of_seconds(2)), 2005);
        assert_eq!(clock.current_time_millis(), 2005);
        assert_eq!(clock.nano_time(), 2005 * 1_000_000 + 1_000_000_000_000);
    }
}
