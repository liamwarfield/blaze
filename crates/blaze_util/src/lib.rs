//! Shared utilities for Blaze: porting macros and small ports of `lib/util`.

pub mod bounded_cache;
pub mod bug_report;
pub mod build_arena;
pub mod compact;
pub mod concurrent;
pub mod exit_code;
pub mod fingerprint;
pub mod graph;
pub mod hash_codes;
pub mod io;
pub mod java_character;
pub mod java_class;
pub mod java_duration;
pub mod java_exception;
pub mod java_hash_map;
pub mod java_idioms;
pub mod java_random;
pub mod java_regex;
pub mod java_stack;
pub mod logging_util;
pub mod net_util;
pub mod process_utils;
pub mod profiler;
pub mod rate_limit;
pub mod semaphore;
pub mod server_logger;
pub mod shared_table;
pub mod string_encoding;
pub mod system_gc;
pub mod system_properties;
pub mod test_type;
pub mod testutil;
pub mod thin_slice;
pub mod thin_str;
pub mod thread_dump_analyzer;
pub mod thread_dumper;
pub mod thread_interrupt;
pub mod uncaught_exception;
pub mod user_utils;

pub use exit_code::DetailedExitCode;
pub use exit_code::ExitCode;
pub use fingerprint::Fingerprint;

/// Fast non-cryptographic hasher for internal maps/sets whose iteration order is not observable
/// (avoids `SipHash-1-3` overhead on hot Skyframe / interner / analysis lookups).
///
/// PORT: no Java counterpart (performance, c44eaf05).
pub type FastBuildHasher = foldhash::fast::RandomState;
/// The hasher of [`FastBuildHasher`] with a fixed seed, for hashes that are stored.
pub type FastFixedState = foldhash::fast::FixedState;
pub type FastHashMap<K, V> = std::collections::HashMap<K, V, FastBuildHasher>;
pub type FastHashSet<K> = std::collections::HashSet<K, FastBuildHasher>;

/// Deterministic fast 64-bit hash (for interner keys and cached hashes).
///
/// PORT: no Java counterpart (performance, c44eaf05).
#[inline]
pub fn fast_hash_one<T: std::hash::Hash + ?Sized>(value: &T) -> u64 {
    use std::hash::BuildHasher as _;
    static STATE: foldhash::fast::FixedState =
        foldhash::fast::FixedState::with_seed(0x9e37_79b9_7f4a_7c15);
    STATE.hash_one(value)
}

static ALLOCATOR_TRIM_HOOK: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();

/// Registers an allocator-specific purge function (e.g. `mi_collect(true)` for mimalloc) to run
/// from [`trim_allocator`].
///
/// PORT: no Java counterpart (performance, c44eaf05).
pub fn register_allocator_trim_hook(hook: fn()) {
    let _ = ALLOCATOR_TRIM_HOOK.set(hook);
}

/// Returns unused freed pages from allocator arenas back to the OS.
/// Guarded by a non-blocking flag so concurrent callers skip rather than serialize.
///
/// PORT: no Java counterpart (performance, baab60e9).
pub fn trim_allocator() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static TRIMMING: AtomicBool = AtomicBool::new(false);
    if TRIMMING
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_ok()
    {
        if let Some(hook) = ALLOCATOR_TRIM_HOOK.get() {
            hook();
        } else {
            #[cfg(all(target_os = "linux", target_env = "gnu"))]
            {
                unsafe extern "C" {
                    fn malloc_trim(pad: usize) -> std::ffi::c_int;
                }
                // SAFETY: `malloc_trim(0)` is a standard thread-safe glibc call.
                unsafe {
                    malloc_trim(0);
                }
            }
        }
        TRIMMING.store(false, Ordering::Release);
    }
}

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
