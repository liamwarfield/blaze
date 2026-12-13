//! Ports of `NetworkMetricsCollector.java` and `SystemNetworkStats.java`.

use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::OnceLock;

use blaze_protos::build_event_stream::build_metrics::NetworkMetrics;
use blaze_protos::build_event_stream::build_metrics::network_metrics::SystemNetworkStats as SystemNetworkStatsProto;
use parking_lot::Mutex;

/// Value class for network IO counters.
// Java: com/google/devtools/build/lib/profiler/SystemNetworkStats.java:46 SystemNetworkStats.NetIoCounter
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NetIoCounter {
    pub bytes_sent: i64,
    pub bytes_recv: i64,
    pub packets_sent: i64,
    pub packets_recv: i64,
}

impl NetIoCounter {
    // Java: com/google/devtools/build/lib/profiler/SystemNetworkStats.java:47 SystemNetworkStats.NetIoCounter.create
    pub fn create(bytes_sent: i64, bytes_recv: i64, packets_sent: i64, packets_recv: i64) -> Self {
        NetIoCounter {
            bytes_sent,
            bytes_recv,
            packets_sent,
            packets_recv,
        }
    }
}

// PORT: skipped (rust-idiom): a static utility class with no state (module functions here): SystemNetworkStats.<init>
// PORT: skipped (platform): Linux x86-64 only (the OS.LINUX branch of getNetIoCounters); the JNI path serves other systems: SystemNetworkStats.getNetIoCountersNative

/// Returns a map from network interface name to the respective I/O counters.
// Java: com/google/devtools/build/lib/profiler/SystemNetworkStats.java:54 SystemNetworkStats.getNetIoCounters
pub fn get_net_io_counters() -> io::Result<HashMap<String, NetIoCounter>> {
    let mut counters_map = HashMap::new();
    get_net_io_counters_linux(&mut counters_map, "/proc/net/dev")?;
    Ok(counters_map)
}

/// `getNetIoCountersLinux`, reading `file` (Java: `/proc/net/dev`).
///
/// The `IOException` of `Files.readAllLines` is returned with the JDK exception's text
/// (`<class>: <message>`). The unchecked exceptions Java does not catch (`subList` on a file of
/// fewer than two lines, `NumberFormatException` from `Long.parseUnsignedLong`) panic.
// Java: com/google/devtools/build/lib/profiler/SystemNetworkStats.java:67 SystemNetworkStats.getNetIoCountersLinux
pub fn get_net_io_counters_linux(
    counters_map: &mut HashMap<String, NetIoCounter>,
    file: &str,
) -> io::Result<()> {
    let text = read_all_lines_text(file)?;
    let lines: Vec<&str> = split_lines(&text);

    // skip table header (first 2 lines)
    // `lines.subList(2, lines.size())` (an ArrayList): `ArrayList.subListRangeCheck`.
    if lines.len() < 2 {
        panic!(
            "java.lang.IllegalArgumentException: fromIndex(2) > toIndex({})",
            lines.len()
        );
    }
    for line in lines.iter().skip(2) {
        let Some(colon_at) = line.find(':') else {
            continue;
        };
        let name = line[..colon_at].trim().to_string();
        // Splitter.on(" ").omitEmptyStrings().trimResults(), Long::parseUnsignedLong.
        let mut fields = Vec::new();
        for field in line[colon_at + 1..].split(' ') {
            let field = field.trim();
            if field.is_empty() {
                continue;
            }
            fields.push(parse_unsigned_long(field));
        }
        if fields.len() > 9 {
            let bytes_recv = fields[0];
            let packets_recv = fields[1];
            let bytes_sent = fields[8];
            let packets_sent = fields[9];
            counters_map.insert(
                name,
                NetIoCounter::create(bytes_sent, bytes_recv, packets_sent, packets_recv),
            );
        }
    }
    Ok(())
}

/// `Long.parseUnsignedLong(s)` (radix 10). A `NumberFormatException` is unchecked and Java's
/// caller does not catch it, so it panics with the exception's text.
///
/// PORT: the JDK 25 source of this method is not in the tree; this is the behaviour of the
/// oracle's JDK 25.0.2 (`~/.cache/blaze/work/sweep-2/probe-1213b/long-oracle-jdk.txt` and
/// `long2-oracle-jdk.txt`, 55 distinct inputs): a leading `-` is "Illegal leading minus sign
/// on unsigned string <s>."; otherwise an optional `+` and one or more UTF-16 units that are
/// `Character.digit(c, 10)` digits (so non-ASCII decimal digits count, and a character beyond
/// the BMP, two surrogates, does not). The value is accumulated from the left, and the first
/// digit that takes it past 2^64 - 1 throws "String value <s> exceeds range of unsigned long.",
/// even when a non-digit follows it; any other malformed input is
/// `NumberFormatException.forInputString` ("For input string: \"<s>\"").
// Java (JDK): java/lang/Long.java Long.parseUnsignedLong(String)
fn parse_unsigned_long(s: &str) -> i64 {
    fn for_input_string(s: &str) -> ! {
        panic!("java.lang.NumberFormatException: For input string: \"{s}\"")
    }
    let units: Vec<u16> = s.encode_utf16().collect();
    let Some(&first) = units.first() else {
        for_input_string(s)
    };
    if first == u16::from(b'-') {
        panic!(
            "java.lang.NumberFormatException: Illegal leading minus sign on unsigned string {s}."
        );
    }
    let digits = if first == u16::from(b'+') {
        &units[1..]
    } else {
        &units[..]
    };
    if digits.is_empty() {
        for_input_string(s);
    }
    let mut value: u64 = 0;
    for &unit in digits {
        let Some(d) = crate::java_character::digit(unit, 10) else {
            for_input_string(s)
        };
        value = match value
            .checked_mul(10)
            .and_then(|v| v.checked_add(u64::from(d)))
        {
            Some(v) => v,
            None => panic!(
                "java.lang.NumberFormatException: String value {s} exceeds range of unsigned long."
            ),
        };
    }
    // `long` holds the unsigned value's bits.
    value as i64
}

/// The text `Files.readAllLines(path, UTF_8)` reads, or its `IOException` with the JDK
/// exception's text as the message.
///
/// PORT: opening fails as `UnixException.translateToIOException` does (`NoSuchFileException` and
/// `AccessDeniedException` carry the path; `ELOOP` adds " or unable to access attributes of
/// symbolic link"; any other errno is a `FileSystemException` "<path>: <strerror>"), a read error
/// is a plain `IOException` with the strerror text, and malformed UTF-8 is a
/// `MalformedInputException` ("Input length = <n>"; the decoder reports the bytes left over when
/// a sequence is cut off by the end of the file).
// Java (JDK): java/nio/file/Files.java Files.readAllLines
fn read_all_lines_text(file: &str) -> io::Result<String> {
    use crate::io::io_exception_message;
    use std::io::Read;
    let path = crate::io::unix_path_normalize(file);
    let mut f = match std::fs::File::open(file) {
        Ok(f) => f,
        Err(e) => {
            let text = match (e.kind(), e.raw_os_error()) {
                (io::ErrorKind::NotFound, _) => {
                    format!("java.nio.file.NoSuchFileException: {path}")
                }
                (io::ErrorKind::PermissionDenied, _) => {
                    format!("java.nio.file.AccessDeniedException: {path}")
                }
                (_, Some(libc::ELOOP)) => format!(
                    "java.nio.file.FileSystemException: {path}: {} or unable to access attributes of symbolic link",
                    io_exception_message(&e)
                ),
                _ => format!(
                    "java.nio.file.FileSystemException: {path}: {}",
                    io_exception_message(&e)
                ),
            };
            return Err(io::Error::other(text));
        }
    };
    let mut bytes = Vec::new();
    if let Err(e) = f.read_to_end(&mut bytes) {
        return Err(io::Error::other(format!(
            "java.io.IOException: {}",
            io_exception_message(&e)
        )));
    }
    let len = bytes.len();
    String::from_utf8(bytes).map_err(|e| {
        let e = e.utf8_error();
        let n = e.error_len().unwrap_or(len - e.valid_up_to());
        io::Error::other(format!(
            "java.nio.charset.MalformedInputException: Input length = {n}"
        ))
    })
}

/// `Files.readAllLines`: lines split at `\n`, `\r\n` or `\r`.
fn split_lines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        match rest.find(['\n', '\r']) {
            Some(i) => {
                lines.push(&rest[..i]);
                let skip = if rest[i..].starts_with("\r\n") { 2 } else { 1 };
                rest = &rest[i + skip..];
            }
            None => {
                lines.push(rest);
                break;
            }
        }
    }
    lines
}

/// Aggregated system network usages over all interfaces except local loopback.
// Java: com/google/devtools/build/lib/profiler/NetworkMetricsCollector.java:127 NetworkMetricsCollector.SystemNetworkUsages
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SystemNetworkUsages {
    pub bytes_sent_per_sec: f64,
    pub bytes_recv_per_sec: f64,
    pub packets_sent_per_sec: f64,
    pub packets_recv_per_sec: f64,
}

impl SystemNetworkUsages {
    pub fn megabits_sent_per_sec(&self) -> f64 {
        bytes_per_sec_to_megabits_per_sec(self.bytes_sent_per_sec)
    }

    pub fn megabits_recv_per_sec(&self) -> f64 {
        bytes_per_sec_to_megabits_per_sec(self.bytes_recv_per_sec)
    }
}

#[derive(Default)]
struct State {
    loopback_interface_names: Option<HashSet<String>>,
    previous_network_io_counters: Option<HashMap<String, NetIoCounter>>,
    system_network_stats: SystemNetworkStatsProto,
}

/// Collects and populates network metrics during an invocation.
// Java: com/google/devtools/build/lib/profiler/NetworkMetricsCollector.java:27 NetworkMetricsCollector
pub struct NetworkMetricsCollector {
    state: Mutex<State>,
}

static INSTANCE: OnceLock<NetworkMetricsCollector> = OnceLock::new();

const CLASS: &str = "com.google.devtools.build.lib.profiler.NetworkMetricsCollector";

impl NetworkMetricsCollector {
    /// The metrics collector (a static singleton instance). Inactive by default.
    pub fn instance() -> &'static NetworkMetricsCollector {
        INSTANCE.get_or_init(|| NetworkMetricsCollector {
            state: Mutex::new(State::default()),
        })
    }

    // Java: com/google/devtools/build/lib/profiler/NetworkMetricsCollector.java:45 NetworkMetricsCollector.collectMetrics
    pub fn collect_metrics(&self) -> Option<NetworkMetrics> {
        let state = self.state.lock();
        if state.system_network_stats.bytes_recv == 0 || state.system_network_stats.bytes_sent == 0
        {
            return None;
        }

        Some(NetworkMetrics {
            system_network_stats: Some(state.system_network_stats),
        })
    }

    // Java: com/google/devtools/build/lib/profiler/NetworkMetricsCollector.java:54 NetworkMetricsCollector.collectSystemNetworkUsages
    pub fn collect_system_network_usages(&self, delta_nanos: f64) -> Option<SystemNetworkUsages> {
        let mut state = self.state.lock();
        if state.loopback_interface_names.is_none() {
            match get_loopback_interface_names() {
                Ok(names) => state.loopback_interface_names = Some(names),
                // Java: com/google/devtools/build/lib/profiler/NetworkMetricsCollector.java:59 NetworkMetricsCollector.collectSystemNetworkUsages
                // PORT: the cause is the SocketException's text (Java prints its trace).
                Err(e) => crate::server_logger::warning(
                    CLASS,
                    "collectSystemNetworkUsages",
                    "Failed to get loopback interface names",
                    Some(&format!(
                        "java.net.SocketException: {}",
                        crate::io::io_exception_message(&e)
                    )),
                ),
            }
        }

        let next_network_io_counters = match get_net_io_counters() {
            Ok(counters) => Some(counters),
            // Java: com/google/devtools/build/lib/profiler/NetworkMetricsCollector.java:67 NetworkMetricsCollector.collectSystemNetworkUsages
            // PORT: the cause is the IOException's text (Java prints its trace).
            Err(e) => {
                crate::server_logger::warning(
                    CLASS,
                    "collectSystemNetworkUsages",
                    "Failed to get Net IO counters",
                    Some(&e.to_string()),
                );
                None
            }
        };

        if state.previous_network_io_counters.is_none() {
            state.previous_network_io_counters = next_network_io_counters.clone();
        }

        let mut usages = None;
        if let (Some(previous), Some(next_counters)) = (
            state.previous_network_io_counters.as_ref(),
            next_network_io_counters.as_ref(),
        ) {
            let mut delta_bytes_sent: i64 = 0;
            let mut delta_bytes_recv: i64 = 0;
            let mut delta_packets_sent: i64 = 0;
            let mut delta_packets_recv: i64 = 0;
            let loopback = state
                .loopback_interface_names
                .as_ref()
                .expect("NullPointerException: loopbackInterfaceNames");
            for (name, previous) in previous {
                if loopback.contains(name) {
                    continue;
                }
                if let Some(next) = next_counters.get(name) {
                    delta_bytes_sent += calc_delta(previous.bytes_sent, next.bytes_sent);
                    delta_bytes_recv += calc_delta(previous.bytes_recv, next.bytes_recv);
                    delta_packets_sent += calc_delta(previous.packets_sent, next.packets_sent);
                    delta_packets_recv += calc_delta(previous.packets_recv, next.packets_recv);
                }
            }

            let stats = &mut state.system_network_stats;
            stats.bytes_recv = stats.bytes_recv.wrapping_add(delta_bytes_recv as u64);
            stats.bytes_sent = stats.bytes_sent.wrapping_add(delta_bytes_sent as u64);
            stats.packets_recv = stats.packets_recv.wrapping_add(delta_packets_recv as u64);
            stats.packets_sent = stats.packets_sent.wrapping_add(delta_packets_sent as u64);

            let u = SystemNetworkUsages {
                bytes_sent_per_sec: calc_value_per_sec(delta_bytes_sent, delta_nanos),
                bytes_recv_per_sec: calc_value_per_sec(delta_bytes_recv, delta_nanos),
                packets_sent_per_sec: calc_value_per_sec(delta_packets_sent, delta_nanos),
                packets_recv_per_sec: calc_value_per_sec(delta_packets_recv, delta_nanos),
            };

            // Java compares a double with the (signed) long getter.
            if u.bytes_sent_per_sec > stats.peak_bytes_sent_per_sec as i64 as f64 {
                stats.peak_bytes_sent_per_sec = u.bytes_sent_per_sec as i64 as u64;
            }
            if u.bytes_recv_per_sec > stats.peak_bytes_recv_per_sec as i64 as f64 {
                stats.peak_bytes_recv_per_sec = u.bytes_recv_per_sec as i64 as u64;
            }
            if u.packets_sent_per_sec > stats.peak_packets_sent_per_sec as i64 as f64 {
                stats.peak_packets_sent_per_sec = u.packets_sent_per_sec as i64 as u64;
            }
            if u.packets_recv_per_sec > stats.peak_packets_recv_per_sec as i64 as f64 {
                stats.peak_packets_recv_per_sec = u.packets_recv_per_sec as i64 as u64;
            }
            usages = Some(u);
        }

        state.previous_network_io_counters = next_network_io_counters;

        usages
    }
}

/// `NetworkInterface.getNetworkInterfaces()` filtered by `isLoopback()`.
///
/// PORT: getifaddrs(3) and `IFF_LOOPBACK`, which is what the JDK reads on Linux.
// Java: com/google/devtools/build/lib/profiler/NetworkMetricsCollector.java:150 NetworkMetricsCollector.getLoopbackInterfaceNames
fn get_loopback_interface_names() -> io::Result<HashSet<String>> {
    let mut result = HashSet::new();
    let mut ifap: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: getifaddrs allocates the list it returns; freeifaddrs releases it below.
    if unsafe { libc::getifaddrs(&mut ifap) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let mut cur = ifap;
    while !cur.is_null() {
        // SAFETY: cur points into the list getifaddrs returned.
        let ifa = unsafe { &*cur };
        if ifa.ifa_flags & (libc::IFF_LOOPBACK as u32) != 0 && !ifa.ifa_name.is_null() {
            // SAFETY: ifa_name is a NUL-terminated string owned by the list.
            let name = unsafe { std::ffi::CStr::from_ptr(ifa.ifa_name) };
            result.insert(crate::string_encoding::latin1_decode(name.to_bytes()).into_owned());
        }
        cur = ifa.ifa_next;
    }
    // SAFETY: ifap came from getifaddrs.
    unsafe { libc::freeifaddrs(ifap) };
    Ok(result)
}

// Java: com/google/devtools/build/lib/profiler/NetworkMetricsCollector.java:162 NetworkMetricsCollector.calcDelta
fn calc_delta(prev: i64, next: i64) -> i64 {
    if (next as u64) < (prev as u64) {
        return next;
    }
    next.wrapping_sub(prev)
}

// Java: com/google/devtools/build/lib/profiler/NetworkMetricsCollector.java:169 NetworkMetricsCollector.calcValuePerSec
fn calc_value_per_sec(delta_value: i64, delta_nanos: f64) -> f64 {
    delta_value as f64 / delta_nanos * 1e9
}

// Java: com/google/devtools/build/lib/profiler/NetworkMetricsCollector.java:173 NetworkMetricsCollector.bytesPerSecToMegabitsPerSec
fn bytes_per_sec_to_megabits_per_sec(bytes_per_sec: f64) -> f64 {
    bytes_per_sec / 1e6 * 8.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(name: &str, bytes: &[u8]) -> String {
        let dir =
            std::env::temp_dir().join(format!("blaze-netstats-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("dev");
        std::fs::write(&path, bytes).unwrap();
        path.to_str().unwrap().to_owned()
    }

    const HEADER: &str = "Inter-|   Receive\n face |bytes    packets\n";

    #[test]
    fn a_missing_file_is_a_no_such_file_exception() {
        let mut map = HashMap::new();
        let e = get_net_io_counters_linux(&mut map, "/nonexistent//proc/net/dev").unwrap_err();
        assert_eq!(
            e.to_string(),
            "java.nio.file.NoSuchFileException: /nonexistent/proc/net/dev"
        );
    }

    #[test]
    fn malformed_utf8_is_a_malformed_input_exception() {
        let path = write("utf8", format!("{HEADER}lo: \u{e9}").as_bytes());
        let mut bytes = std::fs::read(&path).unwrap();
        // A lone continuation byte in place of the two-byte sequence.
        let at = bytes.len() - 2;
        bytes.remove(at);
        std::fs::write(&path, &bytes).unwrap();
        let mut map = HashMap::new();
        let e = get_net_io_counters_linux(&mut map, &path).unwrap_err();
        assert_eq!(
            e.to_string(),
            "java.nio.charset.MalformedInputException: Input length = 1"
        );
    }

    #[test]
    #[should_panic(expected = "java.lang.NumberFormatException: For input string: \"x1\"")]
    fn a_field_that_is_not_a_number_is_an_unchecked_number_format_exception() {
        let path = write(
            "nfe",
            format!("{HEADER}  eth0: 1 2 3 4 5 6 7 8 9 x1\n").as_bytes(),
        );
        let mut map = HashMap::new();
        let _ = get_net_io_counters_linux(&mut map, &path);
    }

    /// `Long.parseUnsignedLong` on the oracle's JDK 25.0.2: every input of
    /// `~/.cache/blaze/work/sweep-2/probe-1213b/long-oracle-jdk.txt` and `long2-oracle-jdk.txt`,
    /// with the value or the `NumberFormatException` it printed.
    #[test]
    fn parse_unsigned_long_matches_the_oracle_jdk() {
        fn input(s: &str) -> String {
            format!("java.lang.NumberFormatException: For input string: \"{s}\"")
        }
        fn range(s: &str) -> String {
            format!(
                "java.lang.NumberFormatException: String value {s} exceeds range of unsigned long."
            )
        }
        fn minus(s: &str) -> String {
            format!(
                "java.lang.NumberFormatException: Illegal leading minus sign on unsigned string {s}."
            )
        }
        let arabic_19 = "\u{661}\u{662}\u{663}\u{664}\u{665}\u{666}\u{667}\u{668}\u{669}\u{660}\u{661}\u{662}\u{663}\u{664}\u{665}\u{666}\u{667}\u{668}\u{669}";
        let arabic_nines_20 = "\u{669}".repeat(20);
        let fullwidth_ones_19 = "\u{ff11}".repeat(19);
        let ok = |s: &str, v: u64| (s.to_string(), Ok(v));
        let err = |s: &str, e: String| (s.to_string(), Err(e));
        let cases: Vec<(String, Result<u64, String>)> = vec![
            err("", input("")),
            err("+", input("+")),
            err("-", minus("-")),
            ok("+5", 5),
            err("-5", minus("-5")),
            ok("+18446744073709551615", u64::MAX),
            ok("18446744073709551615", u64::MAX),
            err("18446744073709551616", range("18446744073709551616")),
            err("99999999999999999999", range("99999999999999999999")),
            err("1844674407370955161x", input("1844674407370955161x")),
            err("x8446744073709551615", input("x8446744073709551615")),
            err("1234567890123456789x0", input("1234567890123456789x0")),
            err("12345678901234567890123", range("12345678901234567890123")),
            ok("\u{661}\u{662}\u{663}", 123),
            ok("\u{ff11}\u{ff12}", 12),
            ok(arabic_19, 1234567890123456789),
            err("1 2", input("1 2")),
            err("0x10", input("0x10")),
            ok("123456789012345678", 123456789012345678),
            ok("1234567890123456789", 1234567890123456789),
            err("99999999999999999999x", range("99999999999999999999x")),
            err("x99999999999999999999", input("x99999999999999999999")),
            err(
                "99999999999999999999999x",
                range("99999999999999999999999x"),
            ),
            ok("0000000000000000000000001", 1),
            err(
                "00000000000000000018446744073709551616",
                range("00000000000000000018446744073709551616"),
            ),
            ok("+0000000000000000000005", 5),
            err("++1234567890123456789", input("++1234567890123456789")),
            err("+-1234567890123456789", input("+-1234567890123456789")),
            err("1234567890123456789+", input("1234567890123456789+")),
            err("18446744073709551619", range("18446744073709551619")),
            err("184467440737095516150", range("184467440737095516150")),
            ok("9999999999999999999", 9999999999999999999),
            ok("9223372036854775808", 9223372036854775808),
            err("+1844674407370955161x", input("+1844674407370955161x")),
            ok("1844674407370955161\u{665}", u64::MAX),
            err(&arabic_nines_20, range(&arabic_nines_20)),
            err(
                "1844674407370955161\u{1d7ce}",
                input("1844674407370955161\u{1d7ce}"),
            ),
            err("\u{1d7ce}", input("\u{1d7ce}")),
            err(
                "12345678901234567\u{1d7ce}",
                input("12345678901234567\u{1d7ce}"),
            ),
            ok("+123456789012345678", 123456789012345678),
            err("1234567890123456x89", input("1234567890123456x89")),
            ok("00000000000000000000", 0),
            ok("+00000000000000000000", 0),
            err("1234567890123456789012x", range("1234567890123456789012x")),
            err("x234567890123456789012", input("x234567890123456789012")),
            ok(&fullwidth_ones_19, 1111111111111111111),
            ok("\u{660}\u{661}", 1),
            ok("\u{1a80}\u{1a90}\u{f29}", 9),
            err("\u{b2}", input("\u{b2}")),
            err("\u{2155}", input("\u{2155}")),
            err("\u{216b}", input("\u{216b}")),
            err("\u{1369}", input("\u{1369}")),
            err("\u{ff21}", input("\u{ff21}")),
            err("a", input("a")),
            err("\u{0}", input("\u{0}")),
        ];
        assert_eq!(cases.len(), 55);
        for (s, want) in cases {
            let got = std::panic::catch_unwind(|| parse_unsigned_long(&s) as u64).map_err(|p| {
                p.downcast_ref::<String>()
                    .cloned()
                    .or_else(|| p.downcast_ref::<&str>().map(|t| t.to_string()))
                    .unwrap_or_default()
            });
            assert_eq!(got, want, "{s:?}");
        }
    }

    #[test]
    #[should_panic(expected = "java.lang.IllegalArgumentException: fromIndex(2) > toIndex(1)")]
    fn a_file_of_one_line_fails_in_sub_list() {
        let path = write("short", b"Inter-|   Receive\n");
        let mut map = HashMap::new();
        let _ = get_net_io_counters_linux(&mut map, &path);
    }

    #[test]
    fn counters_are_read_from_fields_zero_one_eight_and_nine() {
        let path = write(
            "ok",
            format!("{HEADER}  eth0: 1 2 3 4 5 6 7 8 9 10 11\nno colon here\n").as_bytes(),
        );
        let mut map = HashMap::new();
        get_net_io_counters_linux(&mut map, &path).unwrap();
        assert_eq!(map.len(), 1);
        assert_eq!(map["eth0"], NetIoCounter::create(9, 1, 10, 2));
    }
}
