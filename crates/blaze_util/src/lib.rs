//! Shared utilities for Blaze: porting macros and small ports of `lib/util`.

pub mod bug_report;
pub mod build_arena;
pub mod concurrent;
pub mod exit_code;
pub mod fingerprint;
pub mod graph;
pub mod hash_codes;
pub mod io;
pub mod java_duration;
pub mod java_hash_map;
pub mod java_idioms;
pub mod java_regex;
pub mod process_utils;
pub mod profiler;
pub mod rate_limit;
pub mod semaphore;
pub mod server_logger;
pub mod string_encoding;
pub mod test_type;
pub mod thread_dump_analyzer;
pub mod thread_dumper;
pub mod uncaught_exception;

pub use exit_code::DetailedExitCode;
pub use exit_code::ExitCode;
pub use fingerprint::Fingerprint;

/// Returns unused freed pages from glibc malloc arenas back to the OS (`malloc_trim(0)`).
/// Guarded by a non-blocking flag so concurrent callers skip rather than serialize.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub fn trim_allocator() {
    use std::sync::atomic::{AtomicBool, Ordering};
    unsafe extern "C" {
        fn malloc_trim(pad: usize) -> std::ffi::c_int;
    }
    static TRIMMING: AtomicBool = AtomicBool::new(false);
    if TRIMMING
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_ok()
    {
        // SAFETY: `malloc_trim(0)` is a standard thread-safe glibc call.
        unsafe {
            malloc_trim(0);
        }
        TRIMMING.store(false, Ordering::Release);
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
pub fn trim_allocator() {}

/// Marks a point the port has not reached yet. Always fails loudly; never returns a guess.
/// Argument: the Java `Class.method` that would run here.
#[macro_export]
macro_rules! unported {
    ($what:expr) => {
        panic!("blaze: not ported yet: {}", $what)
    };
    ($what:expr, $($arg:tt)+) => {
        panic!("blaze: not ported yet: {}: {}", $what, format_args!($($arg)+))
    };
}

/// Port of Guava `Preconditions.checkState`: panics with the same message as Java would.
#[macro_export]
macro_rules! check_state {
    ($cond:expr) => {
        if !$cond {
            panic!("IllegalStateException");
        }
    };
    ($cond:expr, $($arg:tt)+) => {
        if !$cond {
            panic!("IllegalStateException: {}", format_args!($($arg)+));
        }
    };
}

/// Port of Guava `Preconditions.checkArgument`.
#[macro_export]
macro_rules! check_argument {
    ($cond:expr) => {
        if !$cond {
            panic!("IllegalArgumentException");
        }
    };
    ($cond:expr, $($arg:tt)+) => {
        if !$cond {
            panic!("IllegalArgumentException: {}", format_args!($($arg)+));
        }
    };
}
