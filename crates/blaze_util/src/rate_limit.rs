//! Flogger's `atMostEvery(n, unit)` rate limit of one log statement: at most one record per
//! period, the others counted and skipped. Flogger adds the limit to the logged record's context,
//! which the server log prints after the message:
//! `[CONTEXT ratelimit_period="50 MILLISECONDS" ]`, with ` [skipped: N]` inside the quotes when
//! records were skipped since the last logged one.
//!
//! One [`RateLimitPeriod`] stands for one log statement (Flogger keys the state by log site).
// Java (Flogger): com/google/common/flogger/RateLimitPeriod.java RateLimitPeriod

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// `java.util.concurrent.TimeUnit`, for the period's text (`TimeUnit.toString`, the constant's
/// name) and its length.
// Java (JDK): java/util/concurrent/TimeUnit.java TimeUnit
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(non_camel_case_types, clippy::upper_case_acronyms)]
pub enum TimeUnit {
    NANOSECONDS,
    MICROSECONDS,
    MILLISECONDS,
    SECONDS,
    MINUTES,
    HOURS,
    DAYS,
}

impl TimeUnit {
    /// `name()`.
    pub const fn name(self) -> &'static str {
        match self {
            TimeUnit::NANOSECONDS => "NANOSECONDS",
            TimeUnit::MICROSECONDS => "MICROSECONDS",
            TimeUnit::MILLISECONDS => "MILLISECONDS",
            TimeUnit::SECONDS => "SECONDS",
            TimeUnit::MINUTES => "MINUTES",
            TimeUnit::HOURS => "HOURS",
            TimeUnit::DAYS => "DAYS",
        }
    }

    /// `toNanos(n)`, saturating as Java's does.
    pub const fn to_nanos(self, n: u64) -> u64 {
        let per = match self {
            TimeUnit::NANOSECONDS => 1,
            TimeUnit::MICROSECONDS => 1_000,
            TimeUnit::MILLISECONDS => 1_000_000,
            TimeUnit::SECONDS => 1_000_000_000,
            TimeUnit::MINUTES => 60_000_000_000,
            TimeUnit::HOURS => 3_600_000_000_000,
            TimeUnit::DAYS => 86_400_000_000_000,
        };
        n.saturating_mul(per)
    }
}

/// The `atMostEvery(n, unit)` state of one log statement.
// Java (Flogger): com/google/common/flogger/RateLimitPeriod.java RateLimitPeriod
pub struct RateLimitPeriod {
    n: u64,
    unit: TimeUnit,
    /// When the statement last logged, and how many records it skipped since.
    state: Mutex<(Option<Instant>, u64)>,
}

impl RateLimitPeriod {
    // Java (Flogger): com/google/common/flogger/RateLimitPeriod.java RateLimitPeriod.<init>
    pub const fn new(n: u64, unit: TimeUnit) -> RateLimitPeriod {
        RateLimitPeriod {
            n,
            unit,
            state: Mutex::new((None, 0)),
        }
    }

    fn period(&self) -> Duration {
        Duration::from_nanos(self.unit.to_nanos(self.n))
    }

    /// Whether a record at `now` is logged: `Some(skipped)` (the records skipped since the last
    /// logged one) when it is, `None` when it is skipped. The first record is always logged.
    // Java (Flogger): com/google/common/flogger/RateLimitPeriod.java RateLimitPeriod.check
    pub fn check(&self, now: Instant) -> Option<u64> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match state.0 {
            Some(last) if now.duration_since(last) < self.period() => {
                state.1 += 1;
                None
            }
            _ => {
                let skipped = state.1;
                *state = (Some(now), 0);
                Some(skipped)
            }
        }
    }

    /// `toString()` of the period with the records skipped before this one: `"50 MILLISECONDS"`
    /// or `"50 MILLISECONDS [skipped: 3]"`.
    // Java (Flogger): com/google/common/flogger/RateLimitPeriod.java RateLimitPeriod.toString
    pub fn to_string_with_skipped(&self, skipped: u64) -> String {
        let mut out = format!("{} {}", self.n, self.unit.name());
        if skipped > 0 {
            out.push_str(&format!(" [skipped: {skipped}]"));
        }
        out
    }

    /// The context the server log prints after a logged record's message:
    /// ` [CONTEXT ratelimit_period="<toString>" ]`.
    pub fn log_context(&self, skipped: u64) -> String {
        format!(
            " [CONTEXT ratelimit_period=\"{}\" ]",
            self.to_string_with_skipped(skipped)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logs_once_per_period_and_counts_skips() {
        let limit = RateLimitPeriod::new(50, TimeUnit::MILLISECONDS);
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        assert_eq!(limit.check(t0), Some(0));
        assert_eq!(limit.check(t0 + ms(10)), None);
        assert_eq!(limit.check(t0 + ms(49)), None);
        assert_eq!(limit.check(t0 + ms(50)), Some(2));
        assert_eq!(limit.check(t0 + ms(120)), Some(0));
    }

    /// The oracle's java.log: `... [CONTEXT ratelimit_period="50 MILLISECONDS" ]`.
    #[test]
    fn context_text_is_floggers() {
        let limit = RateLimitPeriod::new(50, TimeUnit::MILLISECONDS);
        assert_eq!(
            limit.log_context(0),
            " [CONTEXT ratelimit_period=\"50 MILLISECONDS\" ]"
        );
        assert_eq!(
            limit.log_context(3),
            " [CONTEXT ratelimit_period=\"50 MILLISECONDS [skipped: 3]\" ]"
        );
    }
}
