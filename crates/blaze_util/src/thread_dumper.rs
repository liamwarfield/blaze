//! `ThreadDumper`: a plain-text dump of every thread of the process, in the format of the JDK's
//! `jdk.internal.vm.ThreadDumper.dumpThreads` (JDK 25, the JDK embedded in Bazel 9.3.2).
//!
//! The format, as the oracle's server writes it (`--experimental_enable_thread_dump`):
//!
//! ```text
//! <pid>
//! <Instant.now()>
//! <Runtime.version()>
//!
//! #<thread id> "<thread name>" <state> <Instant.now()>
//!     at <frame>
//!     ...
//!
//! ```
//!
//! PORT: declared deviation (root's ruling of 2026-12-03 on `--experimental_enable_thread_dump`):
//! Blaze has no JVM, so the dump lists Blaze's own threads and their Rust stacks.
//! - Threads: every task of the process (`/proc/self/task`), by kernel thread id. The id is the
//!   kernel's, not a JVM thread id.
//! - Names: the kernel's thread name (`/proc/self/task/<tid>/comm`). This is the name Blaze
//!   gave the thread (`std::thread::Builder::name`, the ported Java names), cut by Linux to 15
//!   bytes.
//! - States: from the kernel's state letter. `R` is `RUNNABLE`; every other letter (sleeping,
//!   disk wait, stopped) is `WAITING`. Java's `TIMED_WAITING` and `BLOCKED` cannot be told
//!   apart from the kernel's view. No lock lines (`- parking to wait for ...`, `- locked ...`):
//!   Rust's locks keep no owner records.
//! - Frames: each thread's Rust stack, innermost first, as `at <function>(<file>:<line>)`
//!   (Java's `StackTraceElement.toString` shape, `Unknown Source` without debug information).
//!   The stack is captured as instruction pointers by the thread itself, in a signal handler
//!   ([`DUMP_SIGNAL`]), and symbolized afterwards by the dumping thread. The unwinder
//!   (libgcc's `_Unwind_Backtrace`) finds the code's unwind tables without a lock only through
//!   glibc's `_dl_find_object` (glibc 2.35 and later); with an older glibc it takes the loader's
//!   lock, which the interrupted thread may hold, so other threads are listed without frames
//!   there ([`unwinding_in_handler_is_safe`]).
//! - `Runtime.version()`: the JVM's version; Blaze is not a JVM, so the caller passes Blaze's
//!   own name and release (root's ruling of 2026-12-03, review of the thread dumps).
// Java: com/google/devtools/build/lib/util/ThreadDumper.java:20 ThreadDumper

use std::io::{self, Write};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Mutex, Once, OnceLock};
use std::time::{Duration, Instant, SystemTime};

/// The signal that asks a thread to record its stack: the fourth real-time signal glibc leaves
/// to applications (`SIGRTMIN() + 3`). Blaze uses no other real-time signal.
fn dump_signal() -> libc::c_int {
    libc::SIGRTMIN() + 3
}

/// Exposed for the documentation of the deviation; see [`dump_signal`].
pub const DUMP_SIGNAL: &str = "SIGRTMIN+3";

/// How long the dumper waits for one thread to record its stack. A thread that does not answer
/// in time (the signal blocked, or the thread exiting) is listed without frames.
const ANSWER_TIMEOUT: Duration = Duration::from_millis(200);

/// The most frames recorded for one thread.
const MAX_FRAMES: usize = 512;

/// The thread asked to record its stack: its kernel id while the request is open, minus that
/// id while its handler records, [`DONE`] when the frames are in [`FRAMES`], 0 when no request
/// is open.
static TARGET: AtomicI64 = AtomicI64::new(0);
const DONE: i64 = i64::MIN;
static FRAMES: [AtomicUsize; MAX_FRAMES] = [const { AtomicUsize::new(0) }; MAX_FRAMES];
static FRAME_COUNT: AtomicUsize = AtomicUsize::new(0);

/// One dump at a time (the request slots above are shared).
static DUMP_LOCK: Mutex<()> = Mutex::new(());

fn gettid() -> i64 {
    // SAFETY: gettid has no preconditions and is async-signal-safe.
    unsafe { libc::syscall(libc::SYS_gettid) as i64 }
}

/// The signal handler: records the interrupted thread's instruction pointers if it is the
/// thread asked. It does not allocate or take locks; the unwinder reads the stack only.
extern "C" fn record_stack(_signal: libc::c_int) {
    let me = gettid();
    if TARGET
        .compare_exchange(me, -me, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    let mut count = 0usize;
    // SAFETY: trace_unsynchronized walks this thread's own stack; no other thread traces with
    // the slots at the same time (TARGET holds -me until DONE).
    unsafe {
        backtrace::trace_unsynchronized(|frame| {
            if count == MAX_FRAMES {
                return false;
            }
            FRAMES[count].store(frame.ip() as usize, Ordering::Relaxed);
            count += 1;
            true
        });
    }
    FRAME_COUNT.store(count, Ordering::SeqCst);
    TARGET.store(DONE, Ordering::SeqCst);
}

fn install_handler() {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        // SAFETY: a zeroed sigaction is valid; the handler is async-signal-safe (see above).
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = record_stack as *const () as libc::sighandler_t;
            action.sa_flags = libc::SA_RESTART;
            libc::sigemptyset(&mut action.sa_mask);
            libc::sigaction(dump_signal(), &action, std::ptr::null_mut());
        }
    });
}

/// One thread of the dump.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DumpedThread {
    pub id: i64,
    pub name: String,
    pub state: &'static str,
    /// `StackTraceElement.toString()` of each frame, innermost first.
    pub frames: Vec<String>,
}

/// The kernel ids of the process's threads, in increasing order.
fn thread_ids() -> io::Result<Vec<i64>> {
    let mut ids: Vec<i64> = std::fs::read_dir("/proc/self/task")?
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().to_str().and_then(|s| s.parse().ok()))
        .collect();
    ids.sort_unstable();
    Ok(ids)
}

fn thread_name(tid: i64) -> String {
    std::fs::read(format!("/proc/self/task/{tid}/comm"))
        .map(|b| {
            let s = String::from_utf8_lossy(&b).into_owned();
            s.strip_suffix('\n').map(str::to_owned).unwrap_or(s)
        })
        .unwrap_or_default()
}

/// The thread's state, from the kernel's state letter (see the module's deviation note).
fn thread_state(tid: i64) -> &'static str {
    let stat = std::fs::read_to_string(format!("/proc/self/task/{tid}/stat")).unwrap_or_default();
    // "<tid> (<comm>) <state> ...": the comm may hold ')' itself, so the last one ends it.
    let state = stat
        .rfind(')')
        .and_then(|i| stat[i + 1..].trim_start().chars().next());
    match state {
        Some('R') => "RUNNABLE",
        _ => "WAITING",
    }
}

/// Whether the C library is glibc 2.35 or later (`gnu_get_libc_version`), whose
/// `_dl_find_object` lets the unwinder run in a signal handler without the loader's lock.
pub fn unwinding_in_handler_is_safe() -> bool {
    static SAFE: OnceLock<bool> = OnceLock::new();
    *SAFE.get_or_init(|| {
        unsafe extern "C" {
            fn gnu_get_libc_version() -> *const libc::c_char;
        }
        // SAFETY: gnu_get_libc_version returns a static NUL-terminated string.
        let version = unsafe { std::ffi::CStr::from_ptr(gnu_get_libc_version()) }.to_string_lossy();
        let mut parts = version.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
        let (major, minor) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0));
        (major, minor) >= (2, 35)
    })
}

/// Asks thread `tid` for its instruction pointers; empty if it does not answer in time.
fn request_stack(tid: i64) -> Vec<usize> {
    TARGET.store(tid, Ordering::SeqCst);
    // SAFETY: tgkill sends the signal to one thread of this process; the handler is installed.
    let sent = unsafe {
        libc::syscall(
            libc::SYS_tgkill,
            libc::getpid() as libc::c_long,
            tid as libc::c_long,
            dump_signal() as libc::c_long,
        )
    } == 0;
    let deadline = Instant::now() + ANSWER_TIMEOUT;
    if sent {
        while TARGET.load(Ordering::SeqCst) != DONE && Instant::now() < deadline {
            std::thread::sleep(Duration::from_micros(100));
        }
    }
    // Close the request; a handler that has started recording (TARGET == -tid) finishes first.
    if TARGET
        .compare_exchange(tid, 0, Ordering::SeqCst, Ordering::SeqCst)
        .is_ok()
    {
        return Vec::new();
    }
    while TARGET.load(Ordering::SeqCst) != DONE {
        std::hint::spin_loop();
    }
    let count = FRAME_COUNT.load(Ordering::SeqCst);
    let ips = (0..count)
        .map(|i| FRAMES[i].load(Ordering::Relaxed))
        .collect();
    TARGET.store(0, Ordering::SeqCst);
    ips
}

/// The current thread's instruction pointers. Never inlined: [`frames_of`] drops the frames
/// up to this one.
#[inline(never)]
fn own_stack() -> Vec<usize> {
    let mut ips = Vec::new();
    backtrace::trace(|frame| {
        ips.push(frame.ip() as usize);
        ips.len() < MAX_FRAMES
    });
    ips
}

/// `StackTraceElement.toString()` for each function at `ip` (inlined functions first).
fn symbolize(ip: usize, out: &mut Vec<String>) {
    let mut any = false;
    backtrace::resolve(ip as *mut std::ffi::c_void, |symbol| {
        any = true;
        let name = symbol
            .name()
            .map(|n| format!("{n:#}"))
            .unwrap_or_else(|| format!("{ip:#x}"));
        let source = match (symbol.filename(), symbol.lineno()) {
            (Some(file), Some(line)) => format!(
                "{}:{line}",
                file.file_name()
                    .map(|f| f.to_string_lossy().into_owned())
                    .unwrap_or_default()
            ),
            (Some(file), None) => file
                .file_name()
                .map(|f| f.to_string_lossy().into_owned())
                .unwrap_or_default(),
            _ => "Unknown Source".to_owned(),
        };
        out.push(format!("{name}({source})"));
    });
    if !any {
        out.push(format!("{ip:#x}(Unknown Source)"));
    }
}

/// Symbolizes a stack captured in the signal handler or by [`own_stack`], dropping the
/// capturing frames: everything up to [`record_stack`] and the signal trampoline after it
/// (`__restore_rt`, one frame), or everything up to [`own_stack`].
fn frames_of(ips: &[usize], from_signal: bool) -> Vec<String> {
    // The functions at each instruction pointer (inlined ones first). A return address points
    // after the call; resolve the call instruction itself.
    let groups: Vec<Vec<String>> = ips
        .iter()
        .map(|ip| {
            let mut functions = Vec::new();
            symbolize(ip.saturating_sub(1), &mut functions);
            functions
        })
        .collect();
    let capture = if from_signal {
        "blaze_util::thread_dumper::record_stack("
    } else {
        "blaze_util::thread_dumper::own_stack("
    };
    let first = match groups
        .iter()
        .position(|g| g.iter().any(|f| f.starts_with(capture)))
    {
        Some(i) if from_signal => i + 2,
        Some(i) => i + 1,
        None => 0,
    };
    groups.into_iter().skip(first).flatten().collect()
}

/// Every thread of the process with its state and stack.
pub fn collect_threads() -> io::Result<Vec<DumpedThread>> {
    install_handler();
    let _lock = DUMP_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let me = gettid();
    let mut threads = Vec::new();
    for tid in thread_ids()? {
        let state = thread_state(tid);
        let frames = if tid == me {
            frames_of(&own_stack(), false)
        } else {
            if unwinding_in_handler_is_safe() {
                frames_of(&request_stack(tid), true)
            } else {
                Vec::new()
            }
        };
        threads.push(DumpedThread {
            id: tid,
            name: thread_name(tid),
            state,
            frames,
        });
    }
    Ok(threads)
}

/// `jdk.internal.vm.ThreadDumper.dumpThreads(out)` (plain text, UTF-8): the header lines, then
/// each thread. `runtime_version` stands for `Runtime.version()` (see the module's note).
// Java: com/google/devtools/build/lib/util/ThreadDumper.java:29 ThreadDumper.dumpThreads
pub fn dump_threads(out: &mut dyn Write, runtime_version: &str) -> io::Result<()> {
    let threads = collect_threads()?;
    write_dump(
        out,
        std::process::id() as i64,
        runtime_version,
        &threads,
        SystemTime::now,
    )
}

/// The plain-text dump of `threads`; `now` stands for `Instant.now()`, read for the header and
/// once per thread as the JDK does.
// Java (JDK): jdk/internal/vm/ThreadDumper.java ThreadDumper.dumpThreadsToPlainText
pub fn write_dump(
    out: &mut dyn Write,
    pid: i64,
    runtime_version: &str,
    threads: &[DumpedThread],
    now: impl Fn() -> SystemTime,
) -> io::Result<()> {
    writeln!(out, "{pid}")?;
    writeln!(out, "{}", instant_to_string(&now()))?;
    writeln!(out, "{runtime_version}")?;
    writeln!(out)?;
    for thread in threads {
        writeln!(
            out,
            "#{} \"{}\" {} {}",
            thread.id,
            thread.name,
            thread.state,
            instant_to_string(&now())
        )?;
        for frame in &thread.frames {
            writeln!(out, "    at {frame}")?;
        }
        writeln!(out)?;
    }
    out.flush()
}

/// `Instant.toString()` (`DateTimeFormatter.ISO_INSTANT`): `yyyy-MM-ddTHH:mm:ss`, then the
/// nanoseconds as 0, 3, 6 or 9 digits, as needed, and `Z`; a year past 9999 has a `+` and one
/// before 0 a `-`.
// Java (JDK): java/time/Instant.java Instant.toString
pub fn instant_to_string(t: &SystemTime) -> String {
    let (secs, nanos) = match t.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(d) => (d.as_secs() as i64, d.subsec_nanos()),
        Err(e) => {
            let d = e.duration();
            if d.subsec_nanos() == 0 {
                (-(d.as_secs() as i64), 0)
            } else {
                (-(d.as_secs() as i64) - 1, 1_000_000_000 - d.subsec_nanos())
            }
        }
    };
    format_instant(secs, nanos)
}

/// `DateTimeFormatterBuilder.InstantPrinterParser.format` with `fractionalDigits == -2` (the
/// formatter of `ISO_INSTANT`), for `in_sec` seconds and `in_nano` nanoseconds after the epoch.
// Java (JDK): java/time/format/DateTimeFormatterBuilder.java DateTimeFormatterBuilder.InstantPrinterParser.format
pub fn format_instant(in_sec: i64, in_nano: u32) -> String {
    // days in a 400 year cycle = 146097
    // days in a 10,000 year cycle = 146097 * 25
    // seconds per day = 86400
    const SECONDS_PER_10000_YEARS: i64 = 146097 * 25 * 86400;
    const SECONDS_0000_TO_1970: i64 = ((146097 * 5) - (30 * 365 + 7)) * 86400;
    let mut buf = String::new();
    // format mostly using LocalDateTime.toString
    if in_sec >= -SECONDS_0000_TO_1970 {
        // current era
        let zero_secs = in_sec - SECONDS_PER_10000_YEARS + SECONDS_0000_TO_1970;
        let hi = zero_secs.div_euclid(SECONDS_PER_10000_YEARS) + 1;
        let lo = zero_secs.rem_euclid(SECONDS_PER_10000_YEARS);
        let (ldt, _) = local_date_time_to_string(lo - SECONDS_0000_TO_1970);
        if hi > 0 {
            buf.push('+');
            buf.push_str(&hi.to_string());
        }
        buf.push_str(&ldt);
    } else {
        // before current era
        let zero_secs = in_sec + SECONDS_0000_TO_1970;
        let hi = zero_secs / SECONDS_PER_10000_YEARS;
        let lo = zero_secs % SECONDS_PER_10000_YEARS;
        let (ldt, year) = local_date_time_to_string(lo - SECONDS_0000_TO_1970);
        let pos = buf.len();
        buf.push_str(&ldt);
        if hi < 0 {
            if year == -10_000 {
                buf.replace_range(pos..pos + 2, &(hi - 1).to_string());
            } else if lo == 0 {
                buf.insert_str(pos, &hi.to_string());
            } else {
                buf.insert_str(pos + 1, &hi.abs().to_string());
            }
        }
    }
    // add fraction (fractionalDigits == -2: as many digits as needed, in groups of three)
    if in_nano > 0 {
        buf.push('.');
        let mut in_nano = in_nano;
        let mut div = 100_000_000;
        let mut i = 0;
        while in_nano > 0 || i % 3 != 0 {
            let digit = in_nano / div;
            buf.push(char::from(b'0' + digit as u8));
            in_nano -= digit * div;
            div /= 10;
            i += 1;
        }
    }
    buf.push('Z');
    buf
}

/// `LocalDateTime.ofEpochSecond(epoch_second, 0, UTC).toString()`, with `":00"` appended when
/// the second is 0 (as `InstantPrinterParser.format` does), and the year.
// Java (JDK): java/time/LocalDateTime.java LocalDateTime.toString
fn local_date_time_to_string(epoch_second: i64) -> (String, i64) {
    let (year, month, day) = civil_from_days(epoch_second.div_euclid(86_400));
    let sod = epoch_second.rem_euclid(86_400);
    // LocalDate.toString
    let mut buf = String::new();
    if year.abs() < 1000 {
        if year < 0 {
            let mut s = (year - 10000).to_string();
            s.remove(1);
            buf.push_str(&s);
        } else {
            let mut s = (year + 10000).to_string();
            s.remove(0);
            buf.push_str(&s);
        }
    } else {
        if year > 9999 {
            buf.push('+');
        }
        buf.push_str(&year.to_string());
    }
    // LocalTime.toString without nanoseconds, then ":00" for a zero second.
    buf.push_str(&format!(
        "-{month:02}-{day:02}T{:02}:{:02}:{:02}",
        sod / 3600,
        (sod / 60) % 60,
        sod % 60
    ));
    (buf, year)
}

/// Days since 1970-01-01 to the proleptic Gregorian date (Howard Hinnant's `civil_from_days`).
pub fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + if month <= 2 { 1 } else { 0 };
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    /// `Instant.ofEpochSecond(s, n).toString()` on the oracle's JDK 25 (embedded in Bazel
    /// 9.3.2), including years before 0 and after 9999.
    #[test]
    fn format_instant_matches_the_jdk() {
        let cases: [(i64, u32, &str); 18] = [
            (0, 0, "1970-01-01T00:00:00Z"),
            (-1, 0, "1969-12-31T23:59:59Z"),
            (-1, 500000000, "1969-12-31T23:59:59.500Z"),
            (-86400, 0, "1969-12-31T00:00:00Z"),
            (-62167219200, 0, "0000-01-01T00:00:00Z"),
            (-62167219201, 0, "-0001-12-31T23:59:59Z"),
            (-62198755200, 0, "-0001-01-01T00:00:00Z"),
            (-30000000000, 123, "1019-05-04T18:40:00.000000123Z"),
            (253402300799, 0, "9999-12-31T23:59:59Z"),
            (253402300800, 1000000, "+10000-01-01T00:00:00.001Z"),
            (-377705116800, 0, "-9999-01-01T00:00:00Z"),
            (-377705116801, 0, "-10000-12-31T23:59:59Z"),
            (-400000000000, 10000, "-10706-07-03T08:53:20.000010Z"),
            (
                31556889864403199,
                999999999,
                "+1000000000-12-31T23:59:59.999999999Z",
            ),
            (-31557014167219200, 0, "-1000000000-01-01T00:00:00Z"),
            (1796371588, 774000000, "2026-12-04T08:06:28.774Z"),
            (-62135596800, 0, "0001-01-01T00:00:00Z"),
            (-62135596801, 0, "0000-12-31T23:59:59Z"),
        ];
        for (secs, nanos, want) in cases {
            assert_eq!(format_instant(secs, nanos), want, "{secs} {nanos}");
        }
        let before = SystemTime::UNIX_EPOCH - std::time::Duration::from_millis(500);
        assert_eq!(instant_to_string(&before), "1969-12-31T23:59:59.500Z");
    }
    #[test]
    fn write_dump_has_the_jdk_layout() {
        let t = SystemTime::UNIX_EPOCH + Duration::new(1_764_808_463, 684_035_957);
        let threads = vec![
            DumpedThread {
                id: 7,
                name: "skyframe-evalua".to_owned(),
                state: "WAITING",
                frames: vec!["a::b(c.rs:1)".to_owned(), "d::e(Unknown Source)".to_owned()],
            },
            DumpedThread {
                id: 9,
                name: "main".to_owned(),
                state: "RUNNABLE",
                frames: vec![],
            },
        ];
        let mut out = Vec::new();
        write_dump(&mut out, 42, "25.0.2", &threads, || t).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "42\n2025-12-04T00:34:23.684035957Z\n25.0.2\n\n\
             #7 \"skyframe-evalua\" WAITING 2025-12-04T00:34:23.684035957Z\n    at a::b(c.rs:1)\n    at d::e(Unknown Source)\n\n\
             #9 \"main\" RUNNABLE 2025-12-04T00:34:23.684035957Z\n\n"
        );
    }

    #[test]
    fn instant_to_string_drops_zero_digit_groups() {
        let base = SystemTime::UNIX_EPOCH + Duration::from_secs(1_764_808_463);
        assert_eq!(instant_to_string(&base), "2025-12-04T00:34:23Z");
        assert_eq!(
            instant_to_string(&(base + Duration::from_millis(5))),
            "2025-12-04T00:34:23.005Z"
        );
        assert_eq!(
            instant_to_string(&(base + Duration::from_micros(5))),
            "2025-12-04T00:34:23.000005Z"
        );
    }

    /// A parked thread is listed with its name and a stack that reaches its closure.
    #[test]
    fn collect_threads_includes_other_threads_stacks() {
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let handle = std::thread::Builder::new()
            .name("dump-test-park".to_owned())
            .spawn(move || {
                while !stop2.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(5));
                }
            })
            .unwrap();
        std::thread::sleep(Duration::from_millis(20));
        let threads = collect_threads().unwrap();
        stop.store(true, Ordering::SeqCst);
        handle.join().unwrap();
        let parked = threads
            .iter()
            .find(|t| t.name == "dump-test-park")
            .expect("the parked thread is listed");
        assert!(
            parked
                .frames
                .iter()
                .any(|f| f.contains("collect_threads_includes_other_threads_stacks")),
            "{:?}",
            parked.frames
        );
        assert!(
            !parked.frames.iter().any(|f| f.contains("record_stack")),
            "{:?}",
            parked.frames
        );
        let me = threads.iter().find(|t| t.id == gettid()).unwrap();
        assert!(
            me.frames
                .first()
                .is_some_and(|f| f.starts_with("blaze_util::thread_dumper::collect_threads")),
            "{:?}",
            me.frames
        );
    }
}
