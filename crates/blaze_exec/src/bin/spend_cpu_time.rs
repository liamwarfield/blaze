//! Port of the test tool `src/test/shell/integration/spend_cpu_time.cc` (Bazel's `spend_cpu_time`
//! binary, `TestConstants.CPU_TIME_SPENDER_PATH`): uses at least the requested user and system
//! CPU time, then prints the totals.
//!
//! Usage: `spend_cpu_time <user_time_seconds> <system_time_seconds>`.

use std::ffi::CString;
use std::io::Write as _;

// The `libc` crate does not declare `clock()`; glibc's <time.h> does.
unsafe extern "C" {
    fn clock() -> libc::clock_t;
}

/// `CLOCKS_PER_SEC`: one million, as XSI requires (glibc's <bits/time.h>).
const CLOCKS_PER_SEC: libc::clock_t = 1_000_000;

// C++: src/test/shell/integration/spend_cpu_time.cc:31 ElapsedCpuMillisSince
fn elapsed_cpu_millis_since(before: libc::clock_t) -> u64 {
    // SAFETY: clock() takes no arguments and only reads the process's CPU time.
    let now = unsafe { clock() };
    (1000 * (now - before) / CLOCKS_PER_SEC) as u64
}

// C++: src/test/shell/integration/spend_cpu_time.cc:37 ElapsedWallTimeMillisSince
fn elapsed_wall_time_millis_since(before: &libc::timeval) -> u64 {
    let now = gettimeofday();
    ((now.tv_sec * 1000 + now.tv_usec / 1000) - (before.tv_sec * 1000 + before.tv_usec / 1000))
        as u64
}

fn gettimeofday() -> libc::timeval {
    let mut now = libc::timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    // SAFETY: `now` is a valid timeval; a null time zone is allowed.
    unsafe { libc::gettimeofday(&mut now, std::ptr::null_mut()) };
    now
}

// C++: src/test/shell/integration/spend_cpu_time.cc:53 WasteUserTime
fn waste_user_time(millis: u64) {
    // SAFETY: as in elapsed_cpu_millis_since.
    let before = unsafe { clock() };
    while elapsed_cpu_millis_since(before) < millis {
        // Enough work per round that the clock() calls are a small share of the user time; the
        // volatile accesses keep the compiler from removing the loop.
        let mut counter: u64 = 0;
        // SAFETY: reads and writes of a local variable.
        while unsafe { std::ptr::read_volatile(&counter) } < 1_000_000 {
            unsafe { std::ptr::write_volatile(&mut counter, counter + 1) };
        }
    }
}

/// `err(EXIT_FAILURE, msg)`: the program name, the message and the errno text on stderr, then
/// exit status 1.
fn err_exit(msg: &str) -> ! {
    let errno = std::io::Error::last_os_error();
    let progname = std::env::args()
        .next()
        .unwrap_or_else(|| "spend_cpu_time".to_string());
    eprintln!("{progname}: {msg}: {errno}");
    std::process::exit(libc::EXIT_FAILURE);
}

// C++: src/test/shell/integration/spend_cpu_time.cc:73 WasteSystemTime
fn waste_system_time(millis: u64) {
    let current_dir_path = match std::env::current_dir() {
        Ok(p) => p,
        Err(_) => err_exit("getcwd() failed"),
    };
    let current_dir_path = CString::new(current_dir_path.as_os_str().as_encoded_bytes())
        .expect("a path has no NUL byte");

    let before = gettimeofday();
    while elapsed_wall_time_millis_since(&before) < millis {
        // Any system call will do; this one changes nothing.
        // SAFETY: a NUL-terminated path.
        if unsafe { libc::chdir(current_dir_path.as_ptr()) } != 0 {
            err_exit("chdir() failed");
        }
    }
}

// C++: src/test/shell/integration/spend_cpu_time.cc:89 GetResourceUsage
fn get_resource_usage() -> libc::rusage {
    // SAFETY: rusage is plain data; getrusage fills it.
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    if unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut usage) } != 0 {
        err_exit("getrusage() failed");
    }
    usage
}

// C++: src/test/shell/integration/spend_cpu_time.cc:95 GetUsedUserTimeMillis
fn get_used_user_time_millis() -> u64 {
    let usage = get_resource_usage();
    (usage.ru_utime.tv_sec * 1000 + usage.ru_utime.tv_usec / 1000) as u64
}

// C++: src/test/shell/integration/spend_cpu_time.cc:101 GetUsedSystemTimeMillis
fn get_used_system_time_millis() -> u64 {
    let usage = get_resource_usage();
    (usage.ru_stime.tv_sec * 1000 + usage.ru_stime.tv_usec / 1000) as u64
}

// C++: src/test/shell/integration/spend_cpu_time.cc:109 SubtractOrZero
fn subtract_or_zero(minuend: u64, subtrahend: u64) -> u64 {
    minuend.saturating_sub(subtrahend)
}

/// `atoi`: leading white space, an optional sign and the digits that follow; 0 when there are
/// none.
fn atoi(s: &str) -> i32 {
    let s = s.trim_start();
    let (negative, digits) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let mut value: i64 = 0;
    for b in digits.bytes().take_while(u8::is_ascii_digit) {
        value = value.saturating_mul(10).saturating_add(i64::from(b - b'0'));
    }
    (if negative { -value } else { value }) as i32
}

// C++: src/test/shell/integration/spend_cpu_time.cc:120 main
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let progname = args
        .first()
        .cloned()
        .unwrap_or_else(|| "spend_cpu_time".to_string());
    if args.len() != 3 {
        eprintln!("Usage: {progname} <user_time_seconds> <system_time_seconds>");
        std::process::exit(libc::EXIT_FAILURE);
    }

    let requested_user_time_seconds = atoi(&args[1]);
    let requested_system_time_seconds = atoi(&args[2]);

    // System time first: spending it also spends some user time.
    if requested_system_time_seconds > 0 {
        let requested_millis = requested_system_time_seconds as u64 * 1000;
        loop {
            let remaining_millis =
                subtract_or_zero(requested_millis, get_used_system_time_millis());
            if remaining_millis == 0 {
                break;
            }
            waste_system_time(remaining_millis);
        }
    }

    // Then whatever user time is still missing.
    if requested_user_time_seconds > 0 {
        let requested_millis = requested_user_time_seconds as u64 * 1000;
        loop {
            let remaining_millis = subtract_or_zero(requested_millis, get_used_user_time_millis());
            if remaining_millis == 0 {
                break;
            }
            waste_user_time(remaining_millis);
        }
    }

    let mut out = std::io::stdout().lock();
    let _ = writeln!(
        out,
        "Total user time wasted: {} ms",
        get_used_user_time_millis()
    );
    let _ = writeln!(
        out,
        "Total system time wasted: {} ms",
        get_used_system_time_millis()
    );
    let _ = out.flush();
    std::process::exit(libc::EXIT_SUCCESS);
}
