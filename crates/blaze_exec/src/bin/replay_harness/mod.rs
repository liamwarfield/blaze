//! Limits of Blaze's own replay harnesses (`blaze-exec-replay`, `blaze-test-replay`).
//!
//! PORT: no Java counterpart. The harnesses replay spawns from the compact execution log; where
//! the real implementation needs something the log does not record, the harness stops with one
//! error of one shape (root's ruling, 2026-12-12: counted in STATUS as "harness limits").

/// The exit code of a harness limit (1: replay failures, 2: usage).
pub const REPLAY_HARNESS_LIMIT_EXIT_CODE: i32 = 3;

/// Stops the harness: `replay harness limit: the compact execution log does not record <what>`
/// on stderr, exit code [`REPLAY_HARNESS_LIMIT_EXIT_CODE`], no panic backtrace.
pub fn replay_harness_limit(what: &str) -> ! {
    eprintln!("replay harness limit: the compact execution log does not record {what}");
    std::process::exit(REPLAY_HARNESS_LIMIT_EXIT_CODE)
}
