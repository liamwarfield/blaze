//! Port of `lib/util/NetUtil.java`: the short host name of this machine, computed at most once
//! per server and cached (one value for the whole process).

use parking_lot::Mutex;

/// A replacement for `computeShortHostName` (`Supplier<String>`; `None` is Java's null).
type HostnameSupplier = Box<dyn Fn() -> Option<String> + Send>;

/// `hostname` and `hostnameSupplier`, both guarded by the class lock (`synchronized
/// (NetUtil.class)`).
///
/// PORT: Java reads the volatile `hostname` outside the lock first (double-checked locking);
/// here every read takes the lock, with the same results.
struct State {
    /// `hostname`: null until the first `getCachedShortHostName`.
    hostname: Option<String>,
    /// `hostnameSupplier`: `None` stands for its initial value, `NetUtil::computeShortHostName`
    /// (Java sets it to null once `hostname` is set; it is not read again then).
    hostname_supplier: Option<HostnameSupplier>,
}

// Java: com/google/devtools/build/lib/util/NetUtil.java:30 NetUtil.hostname
// Java: com/google/devtools/build/lib/util/NetUtil.java:31 NetUtil.hostnameSupplier
static STATE: Mutex<State> = Mutex::new(State {
    hostname: None,
    hostname_supplier: None,
});

// PORT: skipped (rust-idiom): the private constructor of a static utility class (module items here): NetUtil.<init>

/// Returns the *cached* short hostname (computed at most once per the lifetime of a server). Can
/// take seconds to complete when the cache is cold.
// Java: com/google/devtools/build/lib/util/NetUtil.java:39 NetUtil.getCachedShortHostName
pub fn get_cached_short_host_name() -> String {
    let mut state = STATE.lock();
    if state.hostname.is_none() {
        let supplied = match state.hostname_supplier.take() {
            Some(supplier) => supplier(),
            None => Some(compute_short_host_name()),
        };
        // firstNonNull(hostnameSupplier.get(), "unknown"); hostnameSupplier = null (taken above).
        state.hostname = Some(supplied.unwrap_or_else(|| "unknown".to_owned()));
    }
    state.hostname.clone().unwrap()
}

/// Sets a supplier for the hostname to return from [`get_cached_short_host_name`].
///
/// If not called, the hostname comes from `computeShortHostName`. To prevent multiple different
/// hostnames from being used, it is illegal to call this after [`get_cached_short_host_name`] has
/// been called (an `IllegalStateException`: a panic here). `checkNotNull(override)` holds by the
/// type. The supplier returns `None` for Java's null, which becomes "unknown".
// Java: com/google/devtools/build/lib/util/NetUtil.java:58 NetUtil.overrideHostnameSupplier
#[cfg(any(test, feature = "testing"))]
pub fn override_hostname_supplier(supplier: impl Fn() -> Option<String> + Send + 'static) {
    let mut state = STATE.lock();
    if let Some(hostname) = &state.hostname {
        panic!("java.lang.IllegalStateException: Hostname already set to {hostname}");
    }
    state.hostname_supplier = Some(Box::new(supplier));
}

/// Returns the short hostname or `unknown` if the host name could not be determined. Performs a
/// name service lookup and can take seconds to complete.
///
/// `StringEncoding.platformToInternal(InetAddress.getLocalHost().getHostName())`, with the JDK
/// behaviour recorded from the oracle's JVM (25.0.2) under the server's flags
/// (`~/.cache/blaze/work/sweep-2/netutil-probe/run.sh`, host names set in a UTS namespace):
/// - `InetAddressImpl.getLocalHostName`: `gethostname(2)` into a `NI_MAXHOST + 1` buffer, made a
///   `String` by JNI `NewStringUTF` ([`new_string_utf`]).
/// - "localhost" is answered with the loopback address, whose host name is "localhost".
/// - Any other name is looked up (`getAllByName0(local, false)`, then `lookupAllHostAddr`:
///   `getaddrinfo` with `AI_CANONNAME`, `AF_UNSPEC`) with the name's platform bytes
///   ([`platform_chars`]). A failure is an `UnknownHostException`: "unknown". The address found
///   carries the name it was looked up by, so `getHostName()` is the decoded name.
/// - `platformToInternal` is the identity with `sun.jnu.encoding` ISO-8859-1 on Linux (Blaze's
///   platform model, `string_encoding`), so a char above U+00FF (valid UTF-8 in the host name)
///   stays as it is.
// Java: com/google/devtools/build/lib/util/NetUtil.java:67 NetUtil.computeShortHostName
fn compute_short_host_name() -> String {
    // NI_MAXHOST + 1
    let mut buf = [0u8; 1026];
    // SAFETY: gethostname writes at most buf.len() bytes into buf.
    let rc = unsafe { libc::gethostname(buf.as_mut_ptr().cast::<libc::c_char>(), buf.len()) };
    if rc != 0 {
        // Linux's gethostname(2) fails only for a buffer shorter than the name (ENAMETOOLONG;
        // names are at most HOST_NAME_MAX = 64 bytes) or a bad address (EFAULT), neither of
        // which this buffer allows.
        unreachable!(
            "gethostname with a {}-byte buffer: {}",
            buf.len(),
            std::io::Error::last_os_error()
        );
    }
    let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    let local = new_string_utf(&buf[..len]);
    if local.iter().copied().eq("localhost".encode_utf16()) {
        return "localhost".to_owned();
    }
    if !lookup_succeeds(&platform_chars(&local)) {
        return "unknown".to_owned();
    }
    host_name_text(&local)
}

/// The decoded host name as Blaze holds it. A Java `String` may hold an unpaired surrogate,
/// which `NewStringUTF` makes from the bytes `ED A0 80`..`ED BF BF` (the oracle's JVM gives
/// NetUtil a name ending in U+D800 for the host name `blaze-probe-euro-\xed\xa0\x80` when its
/// lookup succeeds: netutil-probe/run.sh with hosts2); a Rust `String` cannot.
///
/// PORT: each unpaired surrogate is held as `?`, the byte every reader of the name writes for
/// it at the pin (netutil-probe/EncProbe.java, enc-oracle-jdk.txt): `getBytes(UTF_8)` (the
/// workspace status's BUILD_HOST), `sun.jnu.encoding` ISO-8859-1 (SimpleLogHandler's log file
/// name) and protobuf-java's string fields (BuildStarted.host, SpawnResult's executor host name)
/// all give `3F`. Not reproduced: protobuf-java's java.log warning "Converting ill-formed
/// UTF-16. Your Protocol Buffer will not round trip correctly!" at each such proto write.
fn host_name_text(local: &[u16]) -> String {
    char::decode_utf16(local.iter().copied())
        .map(|c| c.unwrap_or('?'))
        .collect()
}

/// JNI `NewStringUTF` of HotSpot (the oracle's JVM): the UTF-16 length is the number of bytes
/// that are not continuation bytes (`10xxxxxx`), and the chars are decoded one after another until
/// that many are made. A one-byte char, a two-byte or three-byte sequence with continuation bytes
/// is decoded without range checks (overlong forms and surrogates are accepted); any other byte
/// (a continuation byte or `1111xxxx` in lead position, or a lead without its continuation
/// bytes) becomes the char of its own value and one byte is consumed. Bytes past the end read as
/// the C string's terminating NUL.
// Java: (JDK native) HotSpot utf8.cpp UTF8::unicode_length, UTF8::next, UTF8::convert_to_unicode
fn new_string_utf(bytes: &[u8]) -> Vec<u16> {
    let num_chars = bytes.iter().filter(|&&b| b & 0xc0 != 0x80).count();
    let at = |i: usize| u16::from(bytes.get(i).copied().unwrap_or(0));
    let mut result = Vec::with_capacity(num_chars);
    let mut p = 0;
    while result.len() < num_chars {
        let ch = at(p);
        let decoded = match ch >> 4 {
            0x8..=0xb | 0xf => None,
            0xc | 0xd => {
                let ch2 = at(p + 1);
                (ch2 & 0xc0 == 0x80).then(|| (((ch & 0x1f) << 6) | (ch2 & 0x3f), 2))
            }
            0xe => {
                let ch2 = at(p + 1);
                let ch3 = at(p + 2);
                (ch2 & 0xc0 == 0x80 && ch3 & 0xc0 == 0x80)
                    .then(|| (((ch & 0x0f) << 12) | ((ch2 & 0x3f) << 6) | (ch3 & 0x3f), 3))
            }
            _ => Some((ch, 1)),
        };
        let (value, length) = decoded.unwrap_or((ch, 1));
        result.push(value);
        p += length;
    }
    result
}

/// `JNU_GetStringPlatformChars` with the ISO-8859-1 platform charset: one byte per UTF-16 unit,
/// `?` for a unit above 0xFF. The C string ends at its first NUL.
// Java: (JDK native) jni_util.c getString8859_1Chars
fn platform_chars(name: &[u16]) -> Vec<u8> {
    name.iter()
        .map(|&u| if u <= 0xff { u as u8 } else { b'?' })
        .take_while(|&b| b != 0)
        .collect()
}

/// Whether the name service finds an address for `host` (`Inet6AddressImpl.lookupAllHostAddr`:
/// `getaddrinfo(host, NULL, {AI_CANONNAME, AF_UNSPEC})`; any error is an
/// `UnknownHostException`). The JVM uses `Inet6AddressImpl` when the host supports IPv6.
// Java: (JDK native) Inet6AddressImpl.c Java_java_net_Inet6AddressImpl_lookupAllHostAddr
fn lookup_succeeds(host: &[u8]) -> bool {
    let Ok(c_host) = std::ffi::CString::new(host) else {
        return false;
    };
    // SAFETY: an all-zero addrinfo is a valid value (null pointers, zero fields).
    let mut hints: libc::addrinfo = unsafe { std::mem::zeroed() };
    hints.ai_flags = libc::AI_CANONNAME;
    hints.ai_family = libc::AF_UNSPEC;
    let mut res: *mut libc::addrinfo = std::ptr::null_mut();
    // SAFETY: `c_host` is NUL-terminated, `hints` is initialized, and `res` is freed below when
    // the call succeeds.
    let rc = unsafe { libc::getaddrinfo(c_host.as_ptr(), std::ptr::null(), &hints, &mut res) };
    if rc != 0 {
        return false;
    }
    // SAFETY: `res` was allocated by the successful getaddrinfo call above.
    unsafe { libc::freeaddrinfo(res) };
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Vectors recorded from the oracle's JVM: the host name set to these bytes in a UTS
    /// namespace, read back with `InetAddressImpl.getLocalHostName()`
    /// (`~/.cache/blaze/work/sweep-2/netutil-probe`, 2026-12-13).
    #[test]
    fn new_string_utf_matches_the_oracle_jvm() {
        let cases: &[(&[u8], &[u16])] = &[
            (b"x\xf0\x9f\x98\x80", &[0x78, 0xf0]),
            (b"x\xc0\x80y", &[0x78, 0x0000, 0x79]),
            (b"x\xed\xa0\x80", &[0x78, 0xd800]),
            (b"x\xe2\x82", &[0x78, 0xe2]),
            (b"x\xc1\x81", &[0x78, 0x41]),
            (b"x\xe0\x80\x80", &[0x78, 0x0000]),
            (b"x\xe2\x82\xacy", &[0x78, 0x20ac, 0x79]),
            (b"x\xc3\xa9\xe9", &[0x78, 0xe9, 0xe9]),
            (b"x\xe2\x28\xa1", &[0x78, 0xe2, 0x28]),
            (
                b"localhost",
                &[0x6c, 0x6f, 0x63, 0x61, 0x6c, 0x68, 0x6f, 0x73, 0x74],
            ),
        ];
        for (bytes, expected) in cases {
            assert_eq!(new_string_utf(bytes), *expected, "{bytes:x?}");
        }
    }

    #[test]
    fn platform_chars_is_latin1_with_question_marks_up_to_the_first_nul() {
        assert_eq!(platform_chars(&[0x78, 0xe9]), b"x\xe9");
        assert_eq!(platform_chars(&[0x78, 0x20ac]), b"x?");
        assert_eq!(platform_chars(&[0x78, 0x0000, 0x79]), b"x");
    }

    /// The oracle's JVM, host name `blaze-probe-euro-\xed\xa0\x80` with the hosts entry
    /// `blaze-probe-euro-?`: NetUtil gives a name ending in the unpaired surrogate U+D800, which
    /// every reader of the name writes as `?` (enc-oracle-jdk.txt).
    #[test]
    fn an_unpaired_surrogate_in_the_host_name_is_held_as_a_question_mark() {
        let local = new_string_utf(b"blaze-probe-euro-\xed\xa0\x80");
        assert_eq!(local.last(), Some(&0xd800));
        assert_eq!(platform_chars(&local), b"blaze-probe-euro-?");
        assert_eq!(host_name_text(&local), "blaze-probe-euro-?");
        // A pair stays one char.
        assert_eq!(host_name_text(&[0x78, 0xd83d, 0xde00]), "x\u{1f600}");
    }

    /// The oracle's JVM, host name `blaze-probe-utf8-\xc3\xa9` (UTF-8 é) with the hosts entry
    /// `blaze-probe-utf8-\xe9`: NetUtil gives "blaze-probe-utf8-é" (U+00E9): the name is looked
    /// up by its ISO-8859-1 bytes. With only the UTF-8 entry it is "unknown".
    #[test]
    fn a_utf8_host_name_is_looked_up_by_its_latin1_bytes() {
        let local = new_string_utf(b"blaze-probe-utf8-\xc3\xa9");
        assert_eq!(platform_chars(&local), b"blaze-probe-utf8-\xe9");
        assert_eq!(
            String::from_utf16(&local).unwrap(),
            "blaze-probe-utf8-\u{e9}"
        );
    }
}
