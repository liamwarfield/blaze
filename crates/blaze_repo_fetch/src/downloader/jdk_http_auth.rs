//! The JDK state and proxy authentication that Bazel's downloader runs on.
//!
//! PORT: Bazel downloads with `java.net.HttpURLConnection` (the JDK's http protocol handler), and
//! `ProxyHelper` configures it through JVM-wide state: the default `Authenticator` and the system
//! property `jdk.http.auth.tunneling.disabledSchemes`. Neither the JDK's classes nor its source
//! are part of Bazel's tree (the oracle's embedded JDK, Zulu 25.0.2, ships no `src.zip`), so this
//! module reproduces what the oracle does, as recorded with `scripts/proxy` (recordings in
//! `tests/data/proxy`, one directory per scenario, described in its `README.md`):
//!
//! - credentials are never sent before the proxy asks: a `CONNECT` or a request through the proxy
//!   gets `Proxy-authorization` only in answer to a 407, or from the authentication cache after an
//!   earlier answer to the same proxy succeeded;
//! - the scheme is chosen among the 407's `Proxy-Authenticate` challenges, Negotiate first, then
//!   Kerberos, then Digest, then NTLM, Basic last; there is no fall back to Basic when the chosen
//!   scheme cannot answer;
//! - `HttpURLConnection` reads `jdk.http.auth.tunneling.disabledSchemes` once, in its static
//!   initialiser, from the system property or else the JDK's `conf/net.properties` (`Basic`).
//!   `ProxyHelper` clears the property when it first sees proxy credentials; if an
//!   `HttpURLConnection` was created earlier in the server's life (a direct download), Basic stays
//!   disabled for tunnels and a `CONNECT` challenge for Basic is never answered;
//! - after a 407 the next request goes on a new connection, up to `http.maxRedirects` (20)
//!   requests per connection object;
//! - Basic encodes `user:password` (the `Authenticator`'s Unicode strings) as ISO-8859-1 (`?` for
//!   a char above U+00FF), or as UTF-8 when the challenge says `charset="UTF-8"`.
//!
//! Digest is a port of the JDK's `DigestAuthentication` (read in the JDK 25.0.1 source, judged by
//! the recordings of the oracle's 25.0.2). NTLM is a port of the JDK's `NTLMAuthentication` and
//! `com.sun.security.ntlm.Client` for the LMv2/NTLMv2 responses the JDK sends by default (the
//! DES-based versions that `ntlm.version` can select are `unported!`); its MD4 (`md4.rs`) is
//! written from RFC 1320. Negotiate/Kerberos (GSS-API) is not applicable (see
//! `select_challenge`): Blaze skips it as the oracle does without Kerberos credentials.

use std::collections::{HashMap, HashSet};
use std::io::Read as _;
use std::sync::{Arc, Mutex, OnceLock};

use blaze_util::string_encoding::latin1_encode_lossy;

use crate::errors::IoException;

mod md2;
mod md4;
mod sha3;

/// `"Java/" + System.getProperty("java.version")`: the `User-Agent` the JDK writes on a
/// `CONNECT` (`http.agent` is not set by Bazel). The version is the oracle's embedded JDK, as
/// recorded on the wire.
pub const JDK_USER_AGENT: &str = "Java/25.0.2";

/// `http.maxRedirects` (default 20): the JDK's bound on requests per connection object while it
/// answers authentication challenges. Recorded: 20 requests, then the JDK gives up.
pub const MAX_REDIRECTS: usize = 20;

/// The name the JDK gives the header it sets itself (`AuthenticationInfo.getHeaderName` for a
/// proxy), as recorded.
pub const PROXY_AUTHORIZATION: &str = "Proxy-authorization";

const TUNNELING_DISABLED_SCHEMES: &str = "jdk.http.auth.tunneling.disabledSchemes";
const PROXYING_DISABLED_SCHEMES: &str = "jdk.http.auth.proxying.disabledSchemes";

/// The values of the JDK's `conf/net.properties` (the oracle's embedded JDK) for the properties
/// read here: `jdk.http.auth.tunneling.disabledSchemes=Basic`; the proxying one is commented out.
fn net_properties_default(key: &str) -> Option<&'static str> {
    match key {
        TUNNELING_DISABLED_SCHEMES => Some("Basic"),
        _ => None,
    }
}

/// `HttpURLConnection.schemesListToSet`: comma-separated, trimmed, lower-cased.
fn schemes_list_to_set(s: Option<&str>) -> HashSet<String> {
    match s {
        None => HashSet::new(),
        Some("") => HashSet::new(),
        Some(s) => s
            .split(',')
            .map(|x| x.trim().to_ascii_lowercase())
            .collect(),
    }
}

/// What `HttpURLConnection`'s static initialiser reads.
#[derive(Debug)]
struct HttpUrlConnectionStatics {
    disabled_tunneling_schemes: HashSet<String>,
    disabled_proxying_schemes: HashSet<String>,
}

/// `PasswordAuthentication` as Bazel's `Authenticator` returns it: Unicode strings
/// (`internalToUnicode` of ProxyHelper's internal strings).
#[derive(Clone, Debug, PartialEq, Eq)]
struct PasswordAuthentication {
    user_name: String,
    password: String,
}

/// The JDK's authentication schemes (`AuthScheme`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AuthScheme {
    Basic,
    Digest,
    Ntlm,
    Negotiate,
    Kerberos,
}

/// An answer to a proxy challenge (`AuthenticationInfo` for a proxy).
#[derive(Clone, Debug)]
pub struct AuthenticationInfo {
    scheme: AuthScheme,
    host: String,
    port: i32,
    realm: String,
    /// The header value to send: Basic's fixed value, or what Digest computed for the request
    /// this answer goes with (`setHeaders` after a 407, `getHeaderValue` for a preemptive use).
    header_value: String,
    /// `DigestAuthentication`'s state (its `Parameters`), one object shared by the cache entry
    /// and every request that uses it; `None` for Basic and NTLM.
    digest: Option<Arc<DigestAuthentication>>,
    /// `NTLMAuthentication`'s client (user, domain, host name, password, version); `None` for
    /// Basic and Digest.
    ntlm: Option<Arc<NtlmAuthentication>>,
}

/// The JDK's authentication cache holds the answer objects and removes them by identity: a
/// Digest answer is the same object whatever header it computed last.
impl PartialEq for AuthenticationInfo {
    fn eq(&self, other: &Self) -> bool {
        self.scheme == other.scheme
            && self.host == other.host
            && self.port == other.port
            && self.realm == other.realm
            && match (&self.digest, &other.digest, &self.ntlm, &other.ntlm) {
                (Some(a), Some(b), _, _) => Arc::ptr_eq(a, b),
                (None, None, Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None, None, None) => self.header_value == other.header_value,
                _ => false,
            }
    }
}

impl Eq for AuthenticationInfo {}

impl AuthenticationInfo {
    /// The header value (`Basic <base64>`, `Digest username=...`).
    pub fn header_value(&self) -> &str {
        &self.header_value
    }

    /// Whether this is an NTLM answer: after it, the next 407 carries the proxy's challenge
    /// (`doingNTLMp2ndStage`, see [`JvmNetState::ntlm_second_stage`]).
    pub fn is_ntlm(&self) -> bool {
        self.scheme == AuthScheme::Ntlm
    }

    /// This answer with `header_value` as the value to send.
    fn with_header_value(&self, header_value: String) -> AuthenticationInfo {
        AuthenticationInfo {
            header_value,
            ..self.clone()
        }
    }
}

/// One `Proxy-Authenticate` challenge: the scheme name (lower case) and its parameters.
#[derive(Debug)]
struct Challenge {
    scheme: String,
    params: Vec<(String, String)>,
    /// The header value as received (`AuthenticationHeader.raw()`).
    raw: String,
}

impl Challenge {
    /// `HeaderParser.findValue`: the first parameter of that name, ignoring case.
    fn find_value(&self, key: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
    }
}

/// Parses one `Proxy-Authenticate` value: the scheme token, then `key=value` or
/// `key="quoted value"` parameters separated by commas.
///
/// PORT: one challenge per header line, as every recorded proxy sends them. A line that holds
/// several challenges is read as one challenge with the first scheme.
fn parse_challenge(raw: &str) -> Challenge {
    let raw_value = raw.to_string();
    let raw = raw.trim();
    let (scheme, rest) = match raw.find([' ', '\t']) {
        Some(i) => (&raw[..i], &raw[i + 1..]),
        None => (raw, ""),
    };
    let mut params = Vec::new();
    let mut chars = rest.chars().peekable();
    loop {
        while chars
            .peek()
            .is_some_and(|c| *c == ',' || c.is_ascii_whitespace())
        {
            chars.next();
        }
        if chars.peek().is_none() {
            break;
        }
        let mut key = String::new();
        while let Some(&c) = chars.peek() {
            if c == '=' || c == ',' {
                break;
            }
            key.push(c);
            chars.next();
        }
        let mut value = String::new();
        if chars.peek() == Some(&'=') {
            chars.next();
            if chars.peek() == Some(&'"') {
                chars.next();
                for c in chars.by_ref() {
                    if c == '"' {
                        break;
                    }
                    value.push(c);
                }
            } else {
                while let Some(&c) = chars.peek() {
                    if c == ',' {
                        break;
                    }
                    value.push(c);
                    chars.next();
                }
            }
        }
        params.push((key.trim().to_string(), value.trim().to_string()));
    }
    Challenge {
        scheme: scheme.to_ascii_lowercase(),
        params,
        raw: raw_value,
    }
}

/// `AuthenticationHeader`: picks the challenge to answer among the response's
/// `Proxy-Authenticate` values, skipping disabled schemes. Preference: Negotiate first, then
/// Kerberos, then Digest, then NTLM, Basic last (recorded: NTLM is chosen over Basic, an unusable
/// Digest over Basic, and nothing falls back to Basic).
fn select_challenge(
    challenges: &[String],
    disabled_schemes: &HashSet<String>,
) -> Option<(AuthScheme, Challenge)> {
    let mut schemes: HashMap<String, Challenge> = HashMap::new();
    for raw in challenges {
        let challenge = parse_challenge(raw);
        if challenge.scheme.is_empty() || disabled_schemes.contains(&challenge.scheme) {
            continue;
        }
        // Of two challenges of one scheme the later is kept: `schemes.put` replaces the earlier
        // (recorded:
        // https-407basic-dup and -dup-rev answer the charset of the later Basic,
        // https-407digest-dup and -dup-rev the algorithm of the later Digest).
        // Java: sun/net/www/protocol/http/AuthenticationHeader.java:180 AuthenticationHeader.parse (JDK 25.0.1)
        // Java: sun/net/www/protocol/http/AuthenticationHeader.java:189 AuthenticationHeader.parse (JDK 25.0.1)
        schemes.insert(challenge.scheme.clone(), challenge);
    }
    // Negotiate, then Kerberos, each only when `NegotiateAuthentication.isSupported` (JDK 25.0.1
    // NegotiateAuthentication.java:93): the JDK tries to make a GSS-API (SPNEGO/Kerberos)
    // `NegotiatorImpl` for the proxy host and caches the answer per host; when it cannot, the
    // scheme is skipped and the choice goes on to the next one.
    // PORT: not applicable (root, 2026-12-13, class C; docs/not-ported.md row "JDK GSS/Kerberos
    // proxy authentication"): Blaze has no GSS-API, so `isSupported` is always false and a
    // Negotiate or Kerberos challenge is skipped. That is what the oracle does on a machine
    // without usable Kerberos credentials (recordings https-407negotiate: nothing is sent;
    // https-407multi, http-407multi: Negotiate is passed over for Digest). An oracle with a
    // usable ticket would answer Negotiate where Blaze goes on to the next scheme.
    // Java: sun/net/www/protocol/http/AuthenticationHeader.java:199 AuthenticationHeader.parse (JDK 25.0.1)
    // Java: sun/net/www/protocol/http/AuthenticationHeader.java:209 AuthenticationHeader.parse (JDK 25.0.1)
    if let Some(c) = schemes.remove("digest") {
        return Some((AuthScheme::Digest, c));
    }
    if let Some(c) = schemes.remove("ntlm") {
        return Some((AuthScheme::Ntlm, c));
    }
    schemes.remove("basic").map(|c| (AuthScheme::Basic, c))
}

/// `BasicAuthentication`'s header value: `user + ":" + password` in ISO-8859-1 (a char above
/// U+00FF becomes `?`), or in UTF-8 when the challenge has `charset="UTF-8"`.
// Java: sun/net/www/protocol/http/BasicAuthentication.java BasicAuthentication.<init> (JDK 25.0.2)
fn basic_header_value(pw: &PasswordAuthentication, is_utf8: bool) -> String {
    use base64::Engine as _;
    let plain = format!("{}:{}", pw.user_name, pw.password);
    let bytes = if is_utf8 {
        plain.into_bytes()
    } else {
        latin1_encode_lossy(&plain).into_owned()
    };
    format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

// --- Digest -------------------------------------------------------------------------------

/// The security property `http.auth.digest.disabledAlgorithms` as the oracle's JDK sets it
/// (`conf/security/java.security:701` of the oracle's install base,
/// `embedded_tools/jdk`).
const DIGEST_DISABLED_ALGORITHMS: &str = "MD5, SHA-1";
const DIGEST_RE_ENABLED_ALGORITHMS: &str = "http.auth.digest.reEnabledAlgorithms";
const DIGEST_QUOTE_PARAMETERS: &str = "http.auth.digest.quoteParameters";

/// What `DigestAuthentication`'s static initialiser reads, once per JVM.
// Java: sun/net/www/protocol/http/DigestAuthentication.java:105 DigestAuthentication.<clinit> (JDK 25.0.1)
#[derive(Debug)]
struct DigestStatics {
    /// `delimCompatFlag` (`http.auth.digest.quoteParameters`): quote `algorithm` and `qop`.
    delim_compat_flag: bool,
    /// `disabledDigests`: the disabled algorithms less the re-enabled ones, upper case.
    disabled_digests: HashSet<String>,
}

/// Java's `String.trim()`: strips the chars up to U+0020 at both ends.
fn java_trim(s: &str) -> &str {
    s.trim_matches(|c: char| c <= ' ')
}

// Java: sun/net/www/protocol/http/DigestAuthentication.java:76 DigestAuthentication.processPropValue (JDK 25.0.1)
fn process_prop_value(input: Option<&str>, the_set: &mut HashSet<String>, add: bool) {
    let Some(input) = input else {
        return;
    };
    for v in input.to_uppercase().split(',') {
        let v = java_trim(v);
        if add {
            the_set.insert(v.to_string());
        } else {
            the_set.remove(v);
        }
    }
}

/// `Parameters.cnonceRepeat`: a cnonce is used for this many requests.
const CNONCE_REPEAT: i32 = 5;
/// `Parameters.cnoncelen`: the number of characters of a cnonce.
const CNONCE_LEN: usize = 40;

/// `cnoncelen / 2` random bytes (Java: `java.util.Random.nextBytes`).
///
/// PORT: the bytes come from the kernel (`/dev/urandom`) instead of `java.util.Random`; either
/// way they are random, and only their mapping to letters is the JDK's (`setNewCnonce`).
fn cnonce_random_bytes() -> [u8; CNONCE_LEN / 2] {
    let mut bb = [0u8; CNONCE_LEN / 2];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bb))
        .expect("reading /dev/urandom");
    bb
}

/// `DigestAuthentication.Parameters`: the state of one Digest answer.
// Java: sun/net/www/protocol/http/DigestAuthentication.java:127 DigestAuthentication.Parameters (JDK 25.0.1)
#[derive(Debug)]
struct DigestParameters {
    /// Whether the challenge offered `qop=auth`.
    server_qop: bool,
    opaque: Option<String>,
    cnonce: String,
    nonce: Option<String>,
    algorithm: Option<String>,
    digest_name: Option<String>,
    charset: Option<String>,
    nc_count: i32,
    userhash: bool,
    cached_ha1: Option<String>,
    redo_cached_ha1: bool,
    cnonce_count: i32,
}

impl DigestParameters {
    // Java: sun/net/www/protocol/http/DigestAuthentication.java:158 Parameters.<init> (JDK 25.0.1)
    fn new() -> DigestParameters {
        let mut p = DigestParameters {
            server_qop: false,
            opaque: None,
            cnonce: String::new(),
            nonce: None,
            algorithm: None,
            digest_name: None,
            charset: None,
            nc_count: 0,
            userhash: false,
            cached_ha1: None,
            redo_cached_ha1: true,
            cnonce_count: 0,
        };
        p.set_new_cnonce();
        p
    }

    /// Each call counts one use of the cnonce; after `CNONCE_REPEAT` uses a new one is made.
    // Java: sun/net/www/protocol/http/DigestAuthentication.java:182 Parameters.getCnonce (JDK 25.0.1)
    fn get_cnonce(&mut self) -> String {
        if self.cnonce_count >= CNONCE_REPEAT {
            self.set_new_cnonce();
        }
        self.cnonce_count += 1;
        self.cnonce.clone()
    }

    // Java: sun/net/www/protocol/http/DigestAuthentication.java:189 Parameters.setNewCnonce (JDK 25.0.1)
    fn set_new_cnonce(&mut self) {
        let bb = cnonce_random_bytes();
        let mut cc = String::with_capacity(CNONCE_LEN);
        for b in bb {
            // `int x = bb[i] + 128`: the signed byte.
            let x = (b as i8 as i32 + 128) as u8;
            cc.push((b'A' + x / 16) as char);
            cc.push((b'A' + x % 16) as char);
        }
        self.cnonce = cc;
        self.cnonce_count = 0;
        self.redo_cached_ha1 = true;
    }

    /// `getCharset() == UTF_8` (else ISO-8859-1).
    // Java: sun/net/www/protocol/http/DigestAuthentication.java:211 Parameters.getCharset (JDK 25.0.1)
    fn is_utf8(&self) -> bool {
        self.charset.as_deref() == Some("UTF-8")
    }

    // Java: sun/net/www/protocol/http/DigestAuthentication.java:221 Parameters.setQop (JDK 25.0.1)
    fn set_qop(&mut self, qop: Option<&str>) {
        if let Some(qop) = qop {
            for item in qop.split(',') {
                if java_trim(item).eq_ignore_ascii_case("auth") {
                    self.server_qop = true;
                    return;
                }
            }
        }
        self.server_qop = false;
    }

    // Java: sun/net/www/protocol/http/DigestAuthentication.java:239 Parameters.setNonce (JDK 25.0.1)
    fn set_nonce(&mut self, s: Option<&str>) -> Result<(), JavaUnchecked> {
        // `if (nonce == null || !s.equals(nonce))`
        let changed = match (&self.nonce, s) {
            (None, _) => true,
            (Some(nonce), Some(s)) => s != nonce,
            // `s.equals` on a null `s`. The message is the JVM's text for it, as recorded
            // (tests/data/proxy/mirror-407digest-cached-nononce/stderr.txt).
            (Some(_), None) => {
                return Err(JavaUnchecked {
                    class: JavaUnchecked::NULL_POINTER,
                    message: "Cannot invoke \"String.equals(Object)\" because \"<parameter1>\" \
                              is null"
                        .to_string(),
                });
            }
        };
        if changed {
            self.nonce = s.map(str::to_string);
            self.nc_count = 0;
            self.redo_cached_ha1 = true;
        }
        Ok(())
    }

    // Java: sun/net/www/protocol/http/DigestAuthentication.java:247 Parameters.getCachedHA1 (JDK 25.0.1)
    fn get_cached_ha1(&self) -> Option<String> {
        if self.redo_cached_ha1 {
            None
        } else {
            self.cached_ha1.clone()
        }
    }

    // Java: sun/net/www/protocol/http/DigestAuthentication.java:255 Parameters.setCachedHA1 (JDK 25.0.1)
    fn set_cached_ha1(&mut self, s: String) {
        self.cached_ha1 = Some(s);
        self.redo_cached_ha1 = false;
    }
}

/// The message digests of `KnownOIDs` (`findMatch`: the standard name, its aliases or the OID,
/// upper case) by their standard names.
///
/// PORT: of `KnownOIDs`, only the message digest entries. A name of any other entry (a cipher, a
/// signature) makes `MessageDigest.getInstance` throw `NoSuchAlgorithmException` in
/// `computeDigest`, so the JDK sends no answer, as for an unknown name; both give `None` here.
// Java: sun/security/util/KnownOIDs.java:420 KnownOIDs.findMatch (JDK 25.0.1)
fn known_oids_digest_std_name(s: &str) -> Option<&'static str> {
    const DIGESTS: [(&str, &[&str]); 15] = [
        // KnownOIDs.java:259-260 MD2, MD5
        ("MD2", &["1.2.840.113549.2.2"]),
        ("MD5", &["1.2.840.113549.2.5"]),
        // KnownOIDs.java:374 SHA_1
        ("SHA-1", &["1.3.14.3.2.26", "SHA", "SHA1"]),
        // KnownOIDs.java:139-150 SHA_256 ... SHAKE256_512
        ("SHA-256", &["2.16.840.1.101.3.4.2.1", "SHA256"]),
        ("SHA-384", &["2.16.840.1.101.3.4.2.2", "SHA384"]),
        ("SHA-512", &["2.16.840.1.101.3.4.2.3", "SHA512"]),
        ("SHA-224", &["2.16.840.1.101.3.4.2.4", "SHA224"]),
        ("SHA-512/224", &["2.16.840.1.101.3.4.2.5", "SHA512/224"]),
        ("SHA-512/256", &["2.16.840.1.101.3.4.2.6", "SHA512/256"]),
        ("SHA3-224", &["2.16.840.1.101.3.4.2.7"]),
        ("SHA3-256", &["2.16.840.1.101.3.4.2.8"]),
        ("SHA3-384", &["2.16.840.1.101.3.4.2.9"]),
        ("SHA3-512", &["2.16.840.1.101.3.4.2.10"]),
        ("SHAKE128-256", &["2.16.840.1.101.3.4.2.11", "SHAKE128"]),
        ("SHAKE256-512", &["2.16.840.1.101.3.4.2.12", "SHAKE256"]),
    ];
    let s = s.to_uppercase();
    DIGESTS
        .iter()
        .find(|(std_name, aliases)| {
            std_name.to_uppercase() == s || aliases.iter().any(|a| a.to_uppercase() == s)
        })
        .map(|(std_name, _)| *std_name)
}

/// `MessageDigest.getInstance(name).digest(input)`, or `None` for `NoSuchAlgorithmException`.
fn message_digest(name: &str) -> Option<fn(&[u8]) -> Vec<u8>> {
    use sha2::Digest as _;
    let f: fn(&[u8]) -> Vec<u8> = match name {
        "SHA-224" => |b| sha2::Sha224::digest(b).to_vec(),
        "SHA-256" => |b| sha2::Sha256::digest(b).to_vec(),
        "SHA-384" => |b| sha2::Sha384::digest(b).to_vec(),
        "SHA-512" => |b| sha2::Sha512::digest(b).to_vec(),
        "SHA-512/224" => |b| sha2::Sha512_224::digest(b).to_vec(),
        "SHA-512/256" => |b| sha2::Sha512_256::digest(b).to_vec(),
        // MD5 and SHA-1 are disabled (`validateDigest` refuses them first) unless the system
        // property `http.auth.digest.reEnabledAlgorithms` re-enables them.
        // PORT: not applicable (root, 2026-12-13, class C; docs/not-ported.md row "JDK networking paths selected only by a JVM system property"): the property can be set only
        // as a JVM system property, which Blaze's server does not take, and Bazel never sets
        // it; the default is what is ported. A loud failure if a test sets the property. The
        // ruling falls if -D forwarding into JvmNetState is added.
        "MD5" | "SHA-1" => panic!(
            "blaze: not applicable: MessageDigest.getInstance({name}) for Digest \
             authentication re-enabled by http.auth.digest.reEnabledAlgorithms"
        ),
        // A proxy's challenge reaches these (`algorithm=SHA3-256`): not disabled by default.
        // Java: sun/security/provider/SunEntries.java:240 SunEntries.<init> (JDK 25.0.1)
        "MD2" => |b| md2::md2(b).to_vec(),
        // Java: sun/security/provider/SunEntries.java:259 SunEntries.<init> (JDK 25.0.1)
        "SHA3-224" => |b| sha3::sha3(28, b),
        "SHA3-256" => |b| sha3::sha3(32, b),
        "SHA3-384" => |b| sha3::sha3(48, b),
        "SHA3-512" => |b| sha3::sha3(64, b),
        // The output lengths are the names' (256 and 512 bits).
        // Java: sun/security/provider/SunEntries.java:267 SunEntries.<init> (JDK 25.0.1)
        "SHAKE128-256" => |b| sha3::shake128(b, 32),
        "SHAKE256-512" => |b| sha3::shake256(b, 64),
        _ => return None,
    };
    Some(f)
}

/// `MessageDigest.getInstance(name).digest(input)` as lower-case hex, for a Digest algorithm
/// this module answers with (`None` for a name it does not know). For tests that check recorded
/// and sent Digest answers: a recorded answer of the oracle checks these functions.
pub fn digest_hex(name: &str, input: &[u8]) -> Option<String> {
    let md = message_digest(name)?;
    Some(md(input).iter().map(|b| format!("{b:02x}")).collect())
}

/// `DigestAuthentication`: the JDK's answer to a Digest challenge (RFC 2617, RFC 7616).
// Java: sun/net/www/protocol/http/DigestAuthentication.java:64 DigestAuthentication (JDK 25.0.1)
#[derive(Debug)]
struct DigestAuthentication {
    realm: String,
    pw: PasswordAuthentication,
    /// `authMethod`: the scheme name (`setHeaders` capitalises it).
    auth_method: Mutex<String>,
    params: Mutex<DigestParameters>,
}

impl DigestAuthentication {
    // Java: sun/net/www/protocol/http/DigestAuthentication.java:287 DigestAuthentication.<init> (JDK 25.0.1)
    fn new(
        realm: String,
        auth_method: String,
        pw: PasswordAuthentication,
        params: DigestParameters,
    ) -> DigestAuthentication {
        DigestAuthentication {
            realm,
            pw,
            auth_method: Mutex::new(auth_method),
            params: Mutex::new(params),
        }
    }

    /// The value for a request to `request_uri` with `method`, counting one more use
    /// (`getHeaderValue`, used for a preemptive answer and after a stale nonce).
    // Java: sun/net/www/protocol/http/DigestAuthentication.java:341 DigestAuthentication.getHeaderValue (JDK 25.0.1)
    fn get_header_value(
        &self,
        statics: &DigestStatics,
        request_uri: &str,
        method: &str,
    ) -> Option<String> {
        let mut params = self.params.lock().unwrap();
        self.get_header_value_impl(statics, &mut params, request_uri, method)
    }

    /// Whether the proxy says the nonce went stale (`stale=true` with a new nonce), which it
    /// then takes over: the same credentials are tried again.
    // Java: sun/net/www/protocol/http/DigestAuthentication.java:354 DigestAuthentication.isAuthorizationStale (JDK 25.0.1)
    fn is_authorization_stale(&self, header: &Challenge) -> bool {
        match header.find_value("stale") {
            Some("true") => {}
            _ => return false,
        }
        let new_nonce = match header.find_value("nonce") {
            Some(n) if !n.is_empty() => n,
            _ => return false,
        };
        self.params
            .lock()
            .unwrap()
            .set_nonce(Some(new_nonce))
            .expect("a nonce is given");
        true
    }

    /// Takes the challenge's parameters and computes the answer for the request to
    /// `request_uri` with `method` (for a tunnel: `connectRequestURI` and `CONNECT`; through the
    /// proxy: `getRequestURI` and the request's method); `Ok(None)` when the JDK sends no
    /// answer, `Err` for the NullPointerException of [`DigestParameters::set_nonce`].
    // Java: sun/net/www/protocol/http/DigestAuthentication.java:375 DigestAuthentication.setHeaders (JDK 25.0.1)
    fn set_headers(
        &self,
        statics: &DigestStatics,
        p: &Challenge,
        request_uri: &str,
        method: &str,
    ) -> Result<Option<String>, JavaUnchecked> {
        let mut params = self.params.lock().unwrap();
        params.set_nonce(p.find_value("nonce"))?;
        Ok(self.set_headers_after_nonce(statics, p, &mut params, request_uri, method))
    }

    /// The rest of [`Self::set_headers`], after the nonce.
    fn set_headers_after_nonce(
        &self,
        statics: &DigestStatics,
        p: &Challenge,
        params: &mut DigestParameters,
        request_uri: &str,
        method: &str,
    ) -> Option<String> {
        params.opaque = p.find_value("opaque").map(str::to_string);
        params.set_qop(p.find_value("qop"));
        // Boolean.valueOf
        params.userhash = p
            .find_value("userhash")
            .is_some_and(|v| v.eq_ignore_ascii_case("true"));
        let charset = match p.find_value("charset") {
            None => "ISO_8859_1".to_string(),
            Some(c) if c.eq_ignore_ascii_case("UTF-8") => c.to_string(),
            // "only UTF-8 is allowed"
            Some(_) => return None,
        };
        params.charset = Some(charset.to_uppercase());

        // `authMethod`, `pw` and `realm` are never null here (getHttpProxyAuthentication).
        params.nonce.as_ref()?;
        {
            let mut auth_method = self.auth_method.lock().unwrap();
            let mut chars = auth_method.chars();
            if let Some(first) = chars.next() {
                *auth_method =
                    first.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase();
            }
        }

        if !set_algorithm_names(p, params) {
            return None;
        }

        if params.server_qop {
            params.set_new_cnonce();
        }

        self.get_header_value_impl(statics, params, request_uri, method)
    }

    /// Calculates the header value for the request URI and method.
    // Java: sun/net/www/protocol/http/DigestAuthentication.java:474 DigestAuthentication.getHeaderValueImpl (JDK 25.0.1)
    fn get_header_value_impl(
        &self,
        statics: &DigestStatics,
        params: &mut DigestParameters,
        uri: &str,
        method: &str,
    ) -> Option<String> {
        let qop = params.server_qop;
        let opaque = params.opaque.clone();
        let cnonce = params.get_cnonce();
        // String concatenation of a null nonce gives "null" (never null after setHeaders).
        let nonce = params.nonce.clone().unwrap_or_else(|| "null".to_string());
        let algorithm = params
            .algorithm
            .clone()
            .expect("setAlgorithmNames ran before any header value");
        let digest = params
            .digest_name
            .clone()
            .expect("setAlgorithmNames ran before any header value");
        if !validate_digest(statics, &digest) {
            return None;
        }
        let utf8 = params.is_utf8();
        let userhash = params.userhash;
        params.nc_count += 1;
        // Integer.toHexString, zero-padded to 8 digits.
        let ncstring = format!("{:08x}", params.nc_count);

        let session = algorithm.ends_with("-sess");

        let response = self.compute_digest(
            params,
            true,
            &self.pw.user_name,
            &self.pw.password,
            &self.realm,
            method,
            uri,
            &nonce,
            &cnonce,
            &ncstring,
            &digest,
            session,
            utf8,
        )?;

        let ncfield = if qop {
            format!("\", nc={ncstring}")
        } else {
            "\"".to_string()
        };

        let (algo_s, qop_s) = if statics.delim_compat_flag {
            // `http.auth.digest.quoteParameters` set: both values quoted.
            (
                format!(", algorithm=\"{algorithm}\""),
                ", qop=\"auth\"".to_string(),
            )
        } else {
            // The default: unquoted, as RFC 7616 section 3.4 writes them.
            (format!(", algorithm={algorithm}"), ", qop=auth".to_string())
        };

        let mut user = self.pw.user_name.clone();
        let mut userhash_field = "";
        if userhash {
            user = compute_userhash(&digest, &user, &self.realm, utf8)?;
            userhash_field = ", userhash=true";
        }

        let auth_method = self.auth_method.lock().unwrap().clone();
        let mut value = format!(
            "{auth_method} username=\"{user}\", realm=\"{}\", nonce=\"{nonce}{ncfield}\
             {userhash_field}, uri=\"{uri}\", response=\"{response}\"{algo_s}",
            self.realm
        );
        if let Some(opaque) = opaque {
            value.push_str(&format!(", opaque=\"{opaque}\""));
        }
        // `if (cnonce != null)`: always (the constructor makes one).
        value.push_str(&format!(", cnonce=\"{cnonce}\""));
        if qop {
            value.push_str(&qop_s);
        }
        Some(value)
    }

    // Java: sun/net/www/protocol/http/DigestAuthentication.java:640 DigestAuthentication.computeDigest (JDK 25.0.1)
    #[allow(clippy::too_many_arguments)]
    fn compute_digest(
        &self,
        params: &mut DigestParameters,
        is_request: bool,
        user_name: &str,
        password: &str,
        realm: &str,
        conn_method: &str,
        request_uri: &str,
        nonce_string: &str,
        cnonce: &str,
        nc_value: &str,
        algorithm: &str,
        session: bool,
        utf8: bool,
    ) -> Option<String> {
        let md = message_digest(algorithm)?;

        let hash_a1 = if session {
            match params.get_cached_ha1() {
                Some(cached) => cached,
                None => {
                    let s = format!("{user_name}:{realm}:");
                    let s1 = encode(&s, Some(password), md, utf8);
                    let a1 = format!("{s1}:{nonce_string}:{cnonce}");
                    let hash_a1 = encode(&a1, None, md, utf8);
                    params.set_cached_ha1(hash_a1.clone());
                    hash_a1
                }
            }
        } else {
            let a1 = format!("{user_name}:{realm}:");
            encode(&a1, Some(password), md, utf8)
        };

        let a2 = if is_request {
            format!("{conn_method}:{request_uri}")
        } else {
            format!(":{request_uri}")
        };
        let hash_a2 = encode(&a2, None, md, false);

        let combo = if params.server_qop {
            // With `qop=auth`: RFC 2617 section 3.2.2.1 (RFC 7616 section 3.4.1).
            format!("{hash_a1}:{nonce_string}:{nc_value}:{cnonce}:auth:{hash_a2}")
        } else {
            // Without qop: the RFC 2069 form.
            format!("{hash_a1}:{nonce_string}:{hash_a2}")
        };
        Some(encode(&combo, None, md, false))
    }
}

/// Reads the challenge's `algorithm` (MD5 when absent) into the parameters: `algorithm` as it
/// goes into the header (`-sess` in lower case) and the message digest's standard name; `false`
/// for an algorithm the JDK does not know.
// Java: sun/net/www/protocol/http/DigestAuthentication.java:442 DigestAuthentication.setAlgorithmNames (JDK 25.0.1)
fn set_algorithm_names(p: &Challenge, params: &mut DigestParameters) -> bool {
    let (mut algorithm, mut digest_name) = match p.find_value("algorithm") {
        // No algorithm: MD5 (RFC 2069; RFC 7616 section 3.3).
        None | Some("") => ("MD5".to_string(), "MD5".to_string()),
        Some(a) => {
            let a = a.to_uppercase();
            (a.clone(), a)
        }
    };
    if algorithm.ends_with("-SESS") {
        digest_name = algorithm[..algorithm.len() - 5].to_string();
        // The `-sess` ending is written in lower case.
        algorithm = format!("{digest_name}-sess");
    }
    if digest_name == "SHA-512-256" {
        digest_name = "SHA-512/256".to_string();
    }
    let Some(std_name) = known_oids_digest_std_name(&digest_name) else {
        // log("unknown algorithm: " + algorithm)
        return false;
    };
    params.algorithm = Some(algorithm);
    params.digest_name = Some(std_name.to_string());
    true
}

/// `false` for a disabled algorithm ("Rejecting digest authentication with insecure algorithm",
/// logged only). Proxy authentication is always checked (the exception is HTTPS server
/// authentication).
// Java: sun/net/www/protocol/http/DigestAuthentication.java:563 DigestAuthentication.validateDigest (JDK 25.0.1)
fn validate_digest(statics: &DigestStatics, name: &str) -> bool {
    !statics.disabled_digests.contains(name)
}

// Java: sun/net/www/protocol/http/DigestAuthentication.java:629 DigestAuthentication.computeUserhash (JDK 25.0.1)
fn compute_userhash(digest: &str, user: &str, realm: &str, utf8: bool) -> Option<String> {
    let md = message_digest(digest)?;
    Some(encode(&format!("{user}:{realm}"), None, md, utf8))
}

/// The digest of `src` (then `passwd`) in the charset, as lower-case hex. For UTF-8, `src` is
/// first normalised to NFC; the password is not.
// Java: sun/net/www/protocol/http/DigestAuthentication.java:707 DigestAuthentication.encode (JDK 25.0.1)
fn encode(src: &str, passwd: Option<&str>, md: fn(&[u8]) -> Vec<u8>, utf8: bool) -> String {
    let mut bytes = if utf8 {
        // Normalizer.normalize(src, Normalizer.Form.NFC).
        // PORT: deviation (root, 2026-12-22): the NFC tables are unicode-normalization's, of
        // Unicode 18.0.0; the JDK's (ICU data) are of Unicode 16.0. The two differ only for a
        // string with a character new in Unicode 17 or 18 (68 of them take part in
        // normalisation); a test asserts the crate's version, so a change of it is seen.
        use unicode_normalization::UnicodeNormalization as _;
        src.nfc().collect::<String>().into_bytes()
    } else {
        // String.getBytes(ISO_8859_1): `?` for a char above U+00FF.
        latin1_encode_lossy(src).into_owned()
    };
    if let Some(passwd) = passwd {
        if utf8 {
            bytes.extend_from_slice(passwd.as_bytes());
        } else {
            // `(byte) passwd[i]`: the low byte of each UTF-16 unit.
            bytes.extend(passwd.encode_utf16().map(|u| u as u8));
        }
    }
    md(&bytes).iter().map(|b| format!("{b:02x}")).collect()
}

// --- NTLM ---------------------------------------------------------------------------------

/// The class statics of `NTLMAuthentication`, read from system properties once per JVM.
// Java: sun/net/www/protocol/http/ntlm/NTLMAuthentication.java:82 NTLMAuthentication.<clinit> (JDK 25.0.1)
#[derive(Debug)]
struct NtlmStatics {
    /// `http.auth.ntlm.domain`, empty when unset: the domain of a user name without `DOMAIN\`.
    default_domain: String,
    /// `jdk.ntlm.cache` (`Boolean.parseBoolean`; unset counts as "true"): whether an answer
    /// that got through goes to the authentication cache.
    ntlm_cache: bool,
}

/// Which responses a type 3 message carries, as the system property `ntlm.version` selects
/// them. Only the NTLMv2 family is ported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct NtlmVersion {
    /// `writeLM`: the LMv2 response.
    write_lm: bool,
    /// `writeNTLM`: the NTLMv2 response.
    write_ntlm: bool,
}

/// `new Client(System.getProperty("ntlm.version"), ...)` in `NTLMAuthentication.init`: an
/// unset property is "LMv2/NTLMv2"; a name `NTLM`'s constructor does not know makes it throw,
/// and `init` then builds the client with the default.
// Java: com/sun/security/ntlm/NTLM.java:65 NTLM.<init> (JDK 25.0.1)
// Java: sun/net/www/protocol/http/ntlm/NTLMAuthentication.java:141 NTLMAuthentication.init (JDK 25.0.1)
fn ntlm_version(property: Option<&str>) -> NtlmVersion {
    let v2 = |write_lm, write_ntlm| NtlmVersion {
        write_lm,
        write_ntlm,
    };
    match property {
        Some("LMv2") => v2(true, false),
        Some("NTLMv2") => v2(false, true),
        // PORT: not applicable (root, 2026-12-13, class C; docs/not-ported.md row "JDK networking paths selected only by a JVM system property"): `ntlm.version` can be set
        // only as a JVM system property, which Blaze's server does not take, and Bazel never
        // sets it; the default (LMv2/NTLMv2) is what is ported. A loud failure if a test sets
        // the property. The ruling falls if -D forwarding into JvmNetState is added.
        Some(v @ ("LM" | "NTLM" | "LM/NTLM" | "NTLM2")) => panic!(
            "blaze: not applicable: ntlm.version={v} (the DES-based NTLMv1 and NTLM2 session \
             responses)"
        ),
        _ => v2(true, true),
    }
}

/// `NTLMAuthentication` and the `Client` it holds: what a proxy's NTLM challenge is answered
/// with. The type 1 and type 3 messages are laid out as MS-NLMP §2.2.1.1 and §2.2.1.3 define
/// them, with the JDK's choices of flags and order.
#[derive(Debug)]
struct NtlmAuthentication {
    /// `InetAddress.getLocalHost().getHostName()`, "localhost" when that fails.
    hostname: String,
    username: String,
    /// The `DOMAIN` of `DOMAIN\user` in upper case, else `http.auth.ntlm.domain`.
    domain: String,
    password: String,
    version: NtlmVersion,
}

/// `validateNTLMCredentials`: the IOException for a NUL in the password or the user name.
// Java: sun/net/www/protocol/http/HttpURLConnection.java:3658 HttpURLConnection.validateNTLMCredentials (JDK 25.0.1)
fn validate_ntlm_credentials(pw: &PasswordAuthentication) -> Result<(), IoException> {
    if pw.password.contains('\0') {
        return Err(IoException::new(
            "NUL character not allowed in NTLM password",
        ));
    }
    if pw.user_name.contains('\0') {
        return Err(IoException::new(
            "NUL character not allowed in NTLM username or domain",
        ));
    }
    Ok(())
}

/// A failure of the type 3 computation (`NTLMException`, a `GeneralSecurityException`):
/// `setHeaders` then returns false.
#[derive(Debug)]
struct NtlmException;

/// A Java unchecked exception thrown while a proxy's challenge is answered: its class (fully
/// qualified) and message. The caller passes it on in the form the JDK gives for its path (see
/// `socket_transport`): wrapped in a `RuntimeException` by `getResponseCode`, or unwrapped out
/// of `connect()` in a tunnel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JavaUnchecked {
    pub class: &'static str,
    pub message: String,
}

impl JavaUnchecked {
    pub const ILLEGAL_ARGUMENT: &'static str = "java.lang.IllegalArgumentException";
    pub const NULL_POINTER: &'static str = "java.lang.NullPointerException";

    /// `Throwable.toString()`: the class name, ": " and the message.
    pub fn to_java_string(&self) -> String {
        format!("{}: {}", self.class, self.message)
    }
}

/// What answering a proxy's challenge can fail with: the JDK's IOException, or an unchecked
/// exception.
#[derive(Debug)]
pub enum AuthError {
    Io(IoException),
    Unchecked(JavaUnchecked),
}

impl From<IoException> for AuthError {
    fn from(e: IoException) -> Self {
        AuthError::Io(e)
    }
}

impl From<JavaUnchecked> for AuthError {
    fn from(e: JavaUnchecked) -> Self {
        AuthError::Unchecked(e)
    }
}

/// `Base64.getDecoder().decode(String)`: the string's ISO-8859-1 bytes (`?` for a char above
/// U+00FF) decoded with the standard alphabet, RFC 4648 section 4. Padding may be left out; the
/// unused low bits of the last character are not checked. `Err` holds the message of the
/// `IllegalArgumentException` the JDK throws:
/// - one byte of input;
/// - a byte outside the alphabet (its value as a signed byte, in hex);
/// - a `=` that does not end a group properly;
/// - a group cut off after one character;
/// - anything after the padding.
///
/// The JDK's decoder takes whole groups of four in a fast loop first; that loop stops at the
/// first byte outside the alphabet and leaves it to the byte-by-byte loop, so the byte-by-byte
/// loop alone gives the same output and errors.
// Java: java/util/Base64.java:592 Base64.Decoder.decode(String) (JDK 25.0.1)
// Java: java/util/Base64.java:704 Base64.Decoder.decodedOutLength (JDK 25.0.1)
// Java: java/util/Base64.java:810 Base64.Decoder.decode0 (JDK 25.0.1)
fn java_base64_decode(s: &str) -> Result<Vec<u8>, String> {
    // RFC 4648 table 1; `=` is told apart below.
    fn value(b: u8) -> Option<u32> {
        match b {
            b'A'..=b'Z' => Some((b - b'A') as u32),
            b'a'..=b'z' => Some((b - b'a') as u32 + 26),
            b'0'..=b'9' => Some((b - b'0') as u32 + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let src = latin1_encode_lossy(s);
    let len = src.len();
    // Base64.java:708-715: the output length is computed first; it refuses a single byte.
    if len == 0 {
        return Ok(Vec::new());
    }
    if len < 2 {
        return Err("Input byte[] should at least have 2 bytes for base64 bytes".to_string());
    }
    let mut dst = Vec::with_capacity(len / 4 * 3 + 2);
    let mut bits: u32 = 0;
    // The bit position of the next character in its group: 18, 12, 6, 0.
    let mut shift: i32 = 18;
    let mut sp = 0;
    while sp < len {
        let b = src[sp];
        sp += 1;
        let Some(v) = value(b) else {
            if b == b'=' {
                // Base64.java:840-845: `=` first in a group, or after two characters without
                // a second `=`, is wrong; otherwise the input ends here.
                let bad_pair = shift == 6 && {
                    if sp == len {
                        true
                    } else {
                        sp += 1;
                        src[sp - 1] != b'='
                    }
                };
                if bad_pair || shift == 18 {
                    return Err("Input byte array has wrong 4-byte ending unit".to_string());
                }
                break;
            }
            // Base64.java:850-852: `Integer.toString` of the signed byte, base 16.
            let signed = b as i8 as i32;
            let hex = if signed < 0 {
                format!("-{:x}", -signed)
            } else {
                format!("{signed:x}")
            };
            return Err(format!("Illegal base64 character {hex}"));
        };
        bits |= v << shift;
        shift -= 6;
        if shift < 0 {
            dst.extend_from_slice(&[(bits >> 16) as u8, (bits >> 8) as u8, bits as u8]);
            shift = 18;
            bits = 0;
        }
    }
    // Base64.java:865-874: a group cut short.
    match shift {
        6 => dst.push((bits >> 16) as u8),
        0 => dst.extend_from_slice(&[(bits >> 16) as u8, (bits >> 8) as u8]),
        12 => return Err("Last unit does not have enough valid bits".to_string()),
        _ => {}
    }
    // Base64.java:877-882: nothing may follow the padding.
    if sp < len {
        return Err(format!(
            "Input byte array has incorrect ending byte at {sp}"
        ));
    }
    Ok(dst)
}

/// The eight bytes of the client challenge (Java: `new java.util.Random().nextBytes`).
///
/// PORT: the bytes come from the kernel (`/dev/urandom`) instead of `java.util.Random`; either
/// way they are random, as for the Digest cnonce.
// Java: sun/net/www/protocol/http/ntlm/NTLMAuthentication.java:235 NTLMAuthentication.buildType3Msg (JDK 25.0.1)
fn ntlm_client_nonce() -> [u8; 8] {
    let mut nonce = [0u8; 8];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut nonce))
        .expect("reading /dev/urandom");
    nonce
}

/// `new Date().getTime()`: milliseconds since 1970-01-01 UTC.
fn current_time_millis() -> i64 {
    match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_millis() as i64,
        Err(e) => -(e.duration().as_millis() as i64),
    }
}

/// HMAC-MD5 (RFC 2104 §2 with MD5 as the hash: 64-byte blocks; a longer key is hashed first;
/// the inner pad repeats 0x36, the outer 0x5C).
fn hmac_md5(key: &[u8], text: &[u8]) -> [u8; 16] {
    use md5::Digest as _;
    const BLOCK: usize = 64;
    let mut k = [0u8; BLOCK];
    if key.len() > BLOCK {
        k[..16].copy_from_slice(&md5::Md5::digest(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut inner = md5::Md5::new();
    inner.update(k.map(|b| b ^ 0x36));
    inner.update(text);
    let mut outer = md5::Md5::new();
    outer.update(k.map(|b| b ^ 0x5c));
    outer.update(inner.finalize());
    outer.finalize().into()
}

/// The NT hash of the password: MD4 of its UTF-16LE form (`calcNTHash` of `getP2`; MS-NLMP
/// §3.3.2 `NTOWFv2`'s inner hash). The JDK pads it to 21 bytes; the v2 responses use the
/// first 16.
// Java: com/sun/security/ntlm/NTLM.java:315 NTLM.calcNTHash (JDK 25.0.1)
// Java: com/sun/security/ntlm/NTLM.java:399 NTLM.getP2 (JDK 25.0.1)
fn ntlm_nt_hash(password: &str) -> [u8; 16] {
    md4::md4(&utf16le(password))
}

fn utf16le(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// `calcV2`: the HMAC-MD5 of the server challenge followed by `blob`, keyed with the NTLMv2
/// hash of `text` (upper-case user name and domain), then `blob` itself (MS-NLMP §3.3.2).
// Java: com/sun/security/ntlm/NTLM.java:368 NTLM.calcV2 (JDK 25.0.1)
// Java: com/sun/security/ntlm/NTLM.java:356 NTLM.hmacMD5 (JDK 25.0.1)
fn ntlm_calc_v2(nthash: &[u8; 16], text: &str, blob: &[u8], challenge: &[u8]) -> Vec<u8> {
    let ntlmv2hash = hmac_md5(nthash, &utf16le(text));
    let mut cn = Vec::with_capacity(8 + blob.len());
    cn.extend_from_slice(challenge);
    cn.extend_from_slice(blob);
    let mut result = hmac_md5(&ntlmv2hash, &cn).to_vec();
    result.extend_from_slice(blob);
    result
}

/// `NTLM.Reader` over a type 2 message. A read that starts past the end fails; a range that
/// runs past the end is filled with zeros (`Arrays.copyOfRange`).
// Java: com/sun/security/ntlm/NTLM.java:126 NTLM.Reader (JDK 25.0.1)
struct NtlmReader<'a>(&'a [u8]);

impl NtlmReader<'_> {
    fn read_int(&self, offset: usize) -> Result<u32, NtlmException> {
        let b = self.0.get(offset..offset + 4).ok_or(NtlmException)?;
        Ok(u32::from_le_bytes(b.try_into().unwrap()))
    }

    fn read_short(&self, offset: usize) -> Result<usize, NtlmException> {
        let b = self.0.get(offset..offset + 2).ok_or(NtlmException)?;
        Ok(u16::from_le_bytes(b.try_into().unwrap()) as usize)
    }

    // Java: com/sun/security/ntlm/NTLM.java:156 NTLM.Reader.readBytes (JDK 25.0.1)
    fn read_bytes(&self, offset: usize, len: usize) -> Result<Vec<u8>, NtlmException> {
        if offset > self.0.len() {
            return Err(NtlmException);
        }
        let mut out = vec![0u8; len];
        let available = (self.0.len() - offset).min(len);
        out[..available].copy_from_slice(&self.0[offset..offset + available]);
        Ok(out)
    }

    // Java: com/sun/security/ntlm/NTLM.java:165 NTLM.Reader.readSecurityBuffer (JDK 25.0.1)
    fn read_security_buffer(&self, offset: usize) -> Result<Vec<u8>, NtlmException> {
        // The offset is a Java int: a value with the top bit set is negative.
        let pos = self.read_int(offset + 4)? as i32;
        if pos == 0 {
            return Ok(Vec::new());
        }
        let len = self.read_short(offset)?;
        if pos < 0 {
            return Err(NtlmException);
        }
        // When `pos + len` passes 2^31 the JDK's int end wraps, but `copyOfRange` subtracts the
        // two in int as well (Arrays.java:3845), which gives `len` back; the copy then starts
        // past the end of the message and fails with ArrayIndexOutOfBoundsException, which
        // becomes the NTLMException (NTLM.java:171-173). `read_bytes` refuses such a start the
        // same way (recorded: tests/data/proxy/http-407ntlm2big).
        self.read_bytes(pos as usize, len)
    }
}

/// `NTLM.Writer`: the fixed part of `header_len` bytes (signature, message type, the fields
/// written at their offsets), then the payload in the order the buffers are written.
// Java: com/sun/security/ntlm/NTLM.java:189 NTLM.Writer (JDK 25.0.1)
struct NtlmWriter {
    bytes: Vec<u8>,
}

impl NtlmWriter {
    // Java: com/sun/security/ntlm/NTLM.java:199 NTLM.Writer.<init> (JDK 25.0.1)
    fn new(message_type: u8, header_len: usize) -> Self {
        let mut bytes = vec![0u8; header_len];
        bytes[..8].copy_from_slice(b"NTLMSSP\0");
        bytes[8] = message_type;
        NtlmWriter { bytes }
    }

    fn write_short(&mut self, offset: usize, number: usize) {
        self.bytes[offset..offset + 2].copy_from_slice(&(number as u16).to_le_bytes());
    }

    fn write_int(&mut self, offset: usize, number: u32) {
        self.bytes[offset..offset + 4].copy_from_slice(&number.to_le_bytes());
    }

    /// A security buffer (length, maximum length, offset) at `offset` for `data` appended to
    /// the payload; `None` writes only the offset, where the payload ends now.
    // Java: com/sun/security/ntlm/NTLM.java:224 NTLM.Writer.writeSecurityBuffer (JDK 25.0.1)
    fn write_security_buffer(
        &mut self,
        offset: usize,
        data: Option<&[u8]>,
    ) -> Result<(), NtlmException> {
        let current = self.bytes.len() as u32;
        match data {
            None => self.write_int(offset + 4, current),
            Some(data) => {
                if data.len() > 65535 {
                    return Err(NtlmException);
                }
                self.write_short(offset, data.len());
                self.write_short(offset + 2, data.len());
                self.write_int(offset + 4, current);
                self.bytes.extend_from_slice(data);
            }
        }
        Ok(())
    }

    /// A string buffer: UTF-16LE when Unicode was negotiated, else ISO-8859-1 (`?` for a char
    /// above U+00FF).
    fn write_string_buffer(
        &mut self,
        offset: usize,
        s: &str,
        unicode: bool,
    ) -> Result<(), NtlmException> {
        let bytes = if unicode {
            utf16le(s)
        } else {
            latin1_encode_lossy(s).into_owned()
        };
        self.write_security_buffer(offset, Some(&bytes))
    }
}

impl NtlmAuthentication {
    /// `NTLMAuthentication.init`: the user name split at its first backslash (the domain before
    /// it in upper case), else the whole name with `http.auth.ntlm.domain`.
    // Java: sun/net/www/protocol/http/ntlm/NTLMAuthentication.java:120 NTLMAuthentication.init (JDK 25.0.1)
    fn new(state: &JvmNetState, pw: &PasswordAuthentication) -> NtlmAuthentication {
        let (username, domain) = match pw.user_name.split_once('\\') {
            None => (
                pw.user_name.clone(),
                state.ntlm_statics().default_domain.clone(),
            ),
            // `toUpperCase(Locale.ROOT)`.
            Some((domain, user)) => (user.to_string(), domain.to_uppercase()),
        };
        NtlmAuthentication {
            hostname: state.local_host_name(),
            username,
            domain,
            password: pw.password.clone(),
            version: ntlm_version(state.system_property("ntlm.version").as_deref()),
        }
    }

    /// `setHeaders`: the header value answering `raw`, the chosen `Proxy-Authenticate` value.
    /// A bare `NTLM` (shorter than six characters) is answered with a type 1 message, anything
    /// longer with a type 3 message for the type 2 message in base64 after `NTLM `. `Ok(None)`
    /// when the type 3 computation fails; `Err` for a type 2 that is not base64 (the decoder's
    /// `IllegalArgumentException`, which `setHeaders` lets through).
    // Java: sun/net/www/protocol/http/ntlm/NTLMAuthentication.java:209 NTLMAuthentication.setHeaders (JDK 25.0.1)
    fn set_headers(&self, raw: &str) -> Result<Option<String>, JavaUnchecked> {
        use base64::Engine as _;
        let encode = |msg: &[u8]| {
            format!(
                "NTLM {}",
                base64::engine::general_purpose::STANDARD.encode(msg)
            )
        };
        // `raw.length()` counts UTF-16 units; a header value is Latin-1, one unit per char.
        if raw.chars().count() < 6 {
            return Ok(Some(encode(&self.type1())));
        }
        let challenge: String = raw.chars().skip(5).collect();
        // Java: sun/net/www/protocol/http/ntlm/NTLMAuthentication.java:235 NTLMAuthentication.buildType3Msg (JDK 25.0.1)
        let type2 = java_base64_decode(&challenge).map_err(|message| JavaUnchecked {
            class: JavaUnchecked::ILLEGAL_ARGUMENT,
            message,
        })?;
        let nonce = ntlm_client_nonce();
        Ok(self
            .type3(&type2, &nonce, current_time_millis())
            .ok()
            .map(|msg| encode(&msg)))
    }

    /// `Client.type1`: the NEGOTIATE_MESSAGE of 32 bytes with flags 0x88207 (Unicode, OEM,
    /// request target, NTLM, always sign, and NTLM2 session security for the v2 family).
    // Java: com/sun/security/ntlm/Client.java:96 Client.type1 (JDK 25.0.1)
    fn type1(&self) -> Vec<u8> {
        let mut p = NtlmWriter::new(1, 32);
        // Every ported version is of the v2 family, which adds 0x80000 to 0x8207.
        p.write_int(12, 0x8207 | 0x80000);
        p.bytes
    }

    /// `Client.type3`: the AUTHENTICATE_MESSAGE answering `type2` with the client challenge
    /// `nonce`, at `time_millis` (the NTLMv2 blob's timestamp).
    // Java: com/sun/security/ntlm/Client.java:119 Client.type3 (JDK 25.0.1)
    fn type3(
        &self,
        type2: &[u8],
        nonce: &[u8; 8],
        time_millis: i64,
    ) -> Result<Vec<u8>, NtlmException> {
        let r = NtlmReader(type2);
        let challenge = r.read_bytes(24, 8)?;
        let input_flags = r.read_int(20)?;
        let unicode = input_flags & 1 == 1;
        let flags = 0x88200 | (input_flags & 3);
        let mut p = NtlmWriter::new(3, 64);
        p.write_string_buffer(28, &self.domain, unicode)?;
        p.write_string_buffer(36, &self.username, unicode)?;
        p.write_string_buffer(44, &self.hostname, unicode)?;
        let nthash = ntlm_nt_hash(&self.password);
        // `username.toUpperCase(Locale.US) + domain`.
        let text = format!("{}{}", self.username.to_uppercase(), self.domain);
        let lm = self
            .version
            .write_lm
            .then(|| ntlm_calc_v2(&nthash, &text, nonce, &challenge));
        let ntlm = if self.version.write_ntlm {
            // The target information of the type 2 message, when its flags say it has one.
            let alist = if input_flags & 0x800000 != 0 {
                r.read_security_buffer(40)?
            } else {
                Vec::new()
            };
            // The blob (MS-NLMP §2.2.2.7 NTLMv2_CLIENT_CHALLENGE): versions 1 and 1, six zero
            // bytes, the time in tenths of microseconds since 1601-01-01 (little-endian), the
            // client challenge, four zero bytes, the target information, four zero bytes.
            let mut blob = Vec::with_capacity(32 + alist.len());
            blob.extend_from_slice(&[1, 1, 0, 0, 0, 0, 0, 0]);
            let filetime = (time_millis + 11_644_473_600_000) * 10_000;
            blob.extend_from_slice(&(filetime as u64).to_le_bytes());
            blob.extend_from_slice(nonce);
            blob.extend_from_slice(&[0, 0, 0, 0]);
            blob.extend_from_slice(&alist);
            blob.extend_from_slice(&[0, 0, 0, 0]);
            Some(ntlm_calc_v2(&nthash, &text, &blob, &challenge))
        } else {
            None
        };
        p.write_security_buffer(12, lm.as_deref())?;
        p.write_security_buffer(20, ntlm.as_deref())?;
        p.write_security_buffer(52, Some(&[]))?;
        p.write_int(60, flags);
        Ok(p.bytes)
    }
}

/// `MessageHeader.filterNTLMResponses("Proxy-Authenticate")`: when one value is `NTLM ` with
/// data after it, the bare `Negotiate` and `Kerberos` values are dropped.
// Java: sun/net/www/MessageHeader.java:173 MessageHeader.filterNTLMResponses (JDK 25.0.1)
pub fn filter_ntlm_responses(values: Vec<String>) -> Vec<String> {
    let has_ntlm_data = values.iter().any(|v| {
        v.chars().count() > 5
            && v.chars()
                .take(5)
                .collect::<String>()
                .eq_ignore_ascii_case("NTLM ")
    });
    if !has_ntlm_data {
        return values;
    }
    values
        .into_iter()
        .filter(|v| !v.eq_ignore_ascii_case("Negotiate") && !v.eq_ignore_ascii_case("Kerberos"))
        .collect()
}

/// The type 3 message the JDK's computation gives for what the type 3 message `msg` carries
/// itself: its domain, user and host fields, its client challenge (the last 8 bytes of its
/// LMv2 response, MS-NLMP §2.2.2.4, or else of the NTLMv2 blob's challenge field) and the time
/// in its NTLMv2 blob (§2.2.2.7), answering `type2` with `password`. Equal to `msg` when both
/// responses are right. For tests that check recorded and sent answers; `None` when `msg` is
/// not a type 3 message of the JDK's layout.
pub fn ntlm_type3_recomputed(msg: &[u8], type2: &[u8], password: &str) -> Option<Vec<u8>> {
    if msg.len() < 64 || &msg[..8] != b"NTLMSSP\0" || msg[8] != 3 {
        return None;
    }
    let buffer = |offset: usize| -> Option<&[u8]> {
        let len = u16::from_le_bytes([msg[offset], msg[offset + 1]]) as usize;
        let pos = u32::from_le_bytes(msg[offset + 4..offset + 8].try_into().unwrap()) as usize;
        msg.get(pos..pos.checked_add(len)?)
    };
    let unicode = msg[60] & 1 == 1;
    let text = |b: &[u8]| -> Option<String> {
        if unicode {
            let units: Vec<u16> = b
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16(&units).ok()
        } else {
            Some(blaze_util::string_encoding::latin1_decode(b).into_owned())
        }
    };
    let lm = buffer(12)?;
    let nt = buffer(20)?;
    let nonce: [u8; 8] = match (lm.len(), nt.len()) {
        (24, _) => lm[16..24].try_into().unwrap(),
        (_, n) if n >= 48 => nt[32..40].try_into().unwrap(),
        _ => return None,
    };
    let time_millis = if nt.len() >= 48 {
        let filetime = u64::from_le_bytes(nt[24..32].try_into().unwrap());
        (filetime / 10_000) as i64 - 11_644_473_600_000
    } else {
        0
    };
    let client = NtlmAuthentication {
        hostname: text(buffer(44)?)?,
        username: text(buffer(36)?)?,
        domain: text(buffer(28)?)?,
        password: password.to_string(),
        version: NtlmVersion {
            write_lm: !lm.is_empty(),
            write_ntlm: !nt.is_empty(),
        },
    };
    client.type3(type2, &nonce, time_millis).ok()
}

/// The JVM-wide state of one Bazel server: its system properties, the default
/// `Authenticator`, the authentication cache, and `HttpURLConnection`'s statics.
#[derive(Debug, Default)]
pub struct JvmNetState {
    /// The system properties: for [`JvmNetState::global`] the process's (the server's `-D`
    /// flags and what Bazel puts there at run time); a fresh state's own table otherwise.
    system_properties: SystemPropertiesSource,
    /// Initialised by the first `HttpURLConnection` (its class initialisation).
    http_url_connection_statics: OnceLock<HttpUrlConnectionStatics>,
    /// Initialised by the first Digest answer (`DigestAuthentication`'s class initialisation).
    digest_statics: OnceLock<DigestStatics>,
    /// Initialised by the first NTLM answer (`NTLMAuthentication`'s class initialisation).
    ntlm_statics: OnceLock<NtlmStatics>,
    /// What `gethostname` gives instead of the machine's name, with a resolver that knows that
    /// name only (tests).
    local_host_name: Mutex<Option<Vec<u8>>>,
    /// Host names [`Self::is_unresolvable_host`] reports as unknown to the resolver (tests).
    unresolvable_hosts: Mutex<HashSet<String>>,
    /// Names the resolver of [`Self::set_local_host_name`] finds besides the machine's (a hosts
    /// file; tests).
    resolvable_host_names: Mutex<Vec<Vec<u8>>>,
    /// `Authenticator.getDefault()` as ProxyHelper sets it: the proxy credentials.
    default_authenticator: Mutex<Option<PasswordAuthentication>>,
    /// `AuthCacheImpl`: proxy answers by (host, port, realm, scheme) and, for preemptive use, by
    /// (host, port).
    auth_cache: Mutex<AuthCache>,
}

/// Where a [`JvmNetState`] keeps its system properties.
#[derive(Debug)]
enum SystemPropertiesSource {
    /// The process's map (`blaze_util::system_properties`), which the server's `-D` flags
    /// fill before any read: the state of [`JvmNetState::global`].
    Process,
    /// A table of its own: a fresh JVM ([`JvmNetState::new`], tests).
    Own(Mutex<HashMap<String, String>>),
}

impl Default for SystemPropertiesSource {
    fn default() -> Self {
        SystemPropertiesSource::Own(Mutex::default())
    }
}

impl SystemPropertiesSource {
    /// `System.getProperty(key)`.
    fn get(&self, key: &str) -> Option<String> {
        match self {
            SystemPropertiesSource::Process => blaze_util::system_properties::get(key),
            SystemPropertiesSource::Own(table) => table.lock().unwrap().get(key).cloned(),
        }
    }

    /// `System.getProperties().putIfAbsent(key, value)`.
    fn put_if_absent(&self, key: &str, value: &str) {
        match self {
            SystemPropertiesSource::Process => {
                blaze_util::system_properties::put_if_absent(key, value)
            }
            SystemPropertiesSource::Own(table) => {
                table
                    .lock()
                    .unwrap()
                    .entry(key.to_string())
                    .or_insert_with(|| value.to_string());
            }
        }
    }
}

#[derive(Debug, Default)]
struct AuthCache {
    by_realm: HashMap<(String, i32, String, AuthScheme), AuthenticationInfo>,
    by_server: HashMap<(String, i32), AuthenticationInfo>,
}

impl JvmNetState {
    /// A fresh JVM (tests).
    pub fn new() -> Self {
        JvmNetState::default()
    }

    /// The state of this process (Bazel's server JVM), with the process's system properties.
    pub fn global() -> &'static JvmNetState {
        static GLOBAL: OnceLock<JvmNetState> = OnceLock::new();
        GLOBAL.get_or_init(|| JvmNetState {
            system_properties: SystemPropertiesSource::Process,
            ..JvmNetState::default()
        })
    }

    /// `System.getProperties().putIfAbsent(key, value)`.
    pub fn put_property_if_absent(&self, key: &str, value: &str) {
        self.system_properties.put_if_absent(key, value)
    }

    /// `System.getProperty`: a system property (a `-D` flag of the server, one Bazel put there,
    /// or one given to a test's state).
    pub(crate) fn system_property(&self, key: &str) -> Option<String> {
        self.system_properties.get(key)
    }

    /// `NetProperties.get`: the system property, else `conf/net.properties`.
    fn net_property(&self, key: &str) -> Option<String> {
        self.system_properties
            .get(key)
            .or_else(|| net_properties_default(key).map(str::to_string))
    }

    /// ProxyHelper's one-time setup when it first sees proxy credentials: the default
    /// `Authenticator` (proxy requests only) and `enableBasicAuthTunneling`. The first caller
    /// wins; later calls change nothing.
    // Java: com/google/devtools/build/lib/bazel/repository/downloader/ProxyHelper.java:312 ProxyHelper.createProxyInfo
    pub fn install_proxy_authenticator(&self, user_name_unicode: &str, password_unicode: &str) {
        let mut authenticator = self.default_authenticator.lock().unwrap();
        if authenticator.is_none() {
            // PORT: the previous default `Authenticator`, to which Bazel's delegates non-proxy
            // requests, is always null: nothing else in Bazel sets one.
            *authenticator = Some(PasswordAuthentication {
                user_name: user_name_unicode.to_string(),
                password: password_unicode.to_string(),
            });
            // Java: ProxyHelper.java:382 ProxyHelper.enableBasicAuthTunneling
            self.put_property_if_absent(TUNNELING_DISABLED_SCHEMES, "");
        }
    }

    /// `HttpURLConnection`'s class initialisation, which happens when the first connection object
    /// is made (`URL.openConnection`). Idempotent.
    pub fn http_url_connection_class_init(&self) {
        self.statics();
    }

    fn statics(&self) -> &HttpUrlConnectionStatics {
        self.http_url_connection_statics.get_or_init(|| {
            let tunneling = self.net_property(TUNNELING_DISABLED_SCHEMES);
            let proxying = self.net_property(PROXYING_DISABLED_SCHEMES);
            HttpUrlConnectionStatics {
                disabled_tunneling_schemes: schemes_list_to_set(tunneling.as_deref()),
                disabled_proxying_schemes: schemes_list_to_set(proxying.as_deref()),
            }
        })
    }

    fn digest_statics(&self) -> &DigestStatics {
        self.digest_statics.get_or_init(|| {
            // NetProperties.getBoolean: Boolean.valueOf of the system or net.properties value.
            let delim_compat_flag = self
                .net_property(DIGEST_QUOTE_PARAMETERS)
                .is_some_and(|v| v.eq_ignore_ascii_case("true"));
            let mut algs = HashSet::new();
            // Start from the algorithms disabled by default (`MD5, SHA-1`) ...
            process_prop_value(Some(DIGEST_DISABLED_ALGORITHMS), &mut algs, true);
            // ... less those the re-enable property names.
            process_prop_value(
                self.net_property(DIGEST_RE_ENABLED_ALGORITHMS).as_deref(),
                &mut algs,
                false,
            );
            DigestStatics {
                delim_compat_flag,
                disabled_digests: algs,
            }
        })
    }

    fn ntlm_statics(&self) -> &NtlmStatics {
        self.ntlm_statics.get_or_init(|| NtlmStatics {
            default_domain: self
                .system_property("http.auth.ntlm.domain")
                .unwrap_or_default(),
            ntlm_cache: self
                .system_property("jdk.ntlm.cache")
                .is_none_or(|v| v.eq_ignore_ascii_case("true")),
        })
    }

    /// Makes [`Self::local_host_name`] see `name` as the machine's host name, which the resolver
    /// knows and no other: for tests that replay recordings made on a machine with that host
    /// name (`scripts/proxy/run` with `PROXY_RUN_HOSTNAME`), where nss-myhostname resolves it.
    pub fn set_local_host_name(&self, name: &str) {
        self.set_local_host_name_bytes(name.as_bytes());
    }

    /// [`Self::set_local_host_name`] with any bytes as the name (`PROXY_RUN_HOSTNAME_HEX`).
    pub fn set_local_host_name_bytes(&self, name: &[u8]) {
        *self.local_host_name.lock().unwrap() = Some(name.to_vec());
    }

    /// Makes the resolver of [`Self::set_local_host_name`] find `name` too: for recordings made
    /// with a hosts entry for it (`scripts/proxy/run` with `PROXY_RUN_HOSTS_NAME_HEX`).
    pub fn add_resolvable_host_name_bytes(&self, name: &[u8]) {
        self.resolvable_host_names
            .lock()
            .unwrap()
            .push(name.to_vec());
    }

    /// Makes the resolver not know `host`: for tests that replay recordings of a name that did
    /// not resolve (`scripts/proxy/run` with `PROXY_RUN_PRIVATE_NET`), without a lookup.
    pub fn set_unresolvable_host(&self, host: &str) {
        self.unresolvable_hosts
            .lock()
            .unwrap()
            .insert(host.to_string());
    }

    /// Whether [`Self::set_unresolvable_host`] named `host`; such a name is not looked up.
    pub fn is_unresolvable_host(&self, host: &str) -> bool {
        self.unresolvable_hosts.lock().unwrap().contains(host)
    }

    /// `InetAddress.getLocalHost().getHostName()`, or "localhost" when `getLocalHost` throws
    /// (`NTLMAuthentication.init`).
    ///
    /// The name `gethostname` gives ("localhost" if it fails) becomes a String as JNI's
    /// `NewStringUTF` makes one ([`new_string_utf`]). "localhost" is answered at once; any other
    /// name is looked up as the platform encoding gives it (ISO-8859-1 in Bazel's server, `?` for
    /// a char above U+00FF), and the answer is the name itself if the lookup finds it, else
    /// "localhost". The recordings `http-407ntlm2-host-*` (host names that are not UTF-8 or not
    /// ASCII) show it: the byte 0xE9 alone gives "hést", which the lookup finds as the same
    /// bytes; the UTF-8 bytes of "é" give U+00E9 too, whose lookup bytes are not the machine's
    /// name, so "localhost".
    ///
    /// PORT: the JDK keeps the answer for five seconds; it is asked again here each time, which
    /// gives the same name.
    // Java: java/net/InetAddress.java:1780 InetAddress.getLocalHost (JDK 25.0.1)
    // Java: sun/net/www/protocol/http/ntlm/NTLMAuthentication.java:136 NTLMAuthentication.init (JDK 25.0.1)
    fn local_host_name(&self) -> String {
        let recorded = self.local_host_name.lock().unwrap().clone();
        let bytes = match &recorded {
            Some(name) => name.clone(),
            None => {
                let mut buf = [0u8; 1025];
                // SAFETY: gethostname writes at most `buf.len()` bytes into `buf`.
                let rc = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) };
                if rc != 0 {
                    return "localhost".to_string();
                }
                let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
                buf[..end].to_vec()
            }
        };
        let name = new_string_utf(&bytes);
        // InetAddress.java:1790: the loopback address, named "localhost".
        if name.iter().copied().eq("localhost".encode_utf16()) {
            return "localhost".to_string();
        }
        // InetAddress.java:1796 getAllByName0, then PlatformResolver.lookupByName (:1126): a NUL
        // is refused before the lookup (`validate`, :1880). Whatever fails is an
        // UnknownHostException: "localhost". The fallback of getAddressesFromNameService (:1714,
        // a name equal to "localhost" ignoring case) gives the loopback address, which is named
        // "localhost" as well (Inet6AddressImpl.java:125 and :129), so it needs no case here.
        if name.contains(&0) {
            return "localhost".to_string();
        }
        let lookup: Vec<u8> = name
            .iter()
            .map(|&u| if u <= 0xFF { u as u8 } else { b'?' })
            .collect();
        let found = match &recorded {
            Some(machine_name) => {
                lookup == *machine_name
                    || self.resolvable_host_names.lock().unwrap().contains(&lookup)
            }
            None => host_name_resolves(&lookup),
        };
        if !found {
            return "localhost".to_string();
        }
        // A lone surrogate (from a modified-UTF-8 sequence for one) is found only under its
        // lookup byte `?` (a hosts entry or DNS name made for that). The type 3 writes the name
        // with `String.getBytes`, which replaces a lone surrogate: U+FFFD in UTF-16LE
        // (String.java:877, :909; UnicodeEncoder.java:53) and `?` in ISO-8859-1
        // (String.java:1047); U+FFFD in its place writes the same bytes both ways.
        // Java: com/sun/security/ntlm/NTLM.java:244 NTLM.Writer.writeSecurityBuffer (JDK 25.0.1)
        String::from_utf16_lossy(&name)
    }

    /// `StaticProperty.userName()` (`System.getProperty("user.name")` read at JVM start). For
    /// [`Self::global`] the server's property (`blaze_util::user_utils::user_name_property`).
    /// For a fresh state: a value given as a system property (the tests' `-Duser.name`, see
    /// [`Self::put_property_if_absent`]), else the name of the passwd entry of `getuid()`,
    /// decoded as ISO-8859-1, or "?" without a passwd entry.
    // Java: jdk/internal/util/StaticProperty.java StaticProperty.userName (JDK 25.0.1)
    pub fn user_name_property(&self) -> String {
        if let SystemPropertiesSource::Process = self.system_properties {
            return blaze_util::user_utils::user_name_property();
        }
        if let Some(v) = self.system_properties.get("user.name") {
            return v;
        }
        // SAFETY: getpwuid_r writes into the provided buffers; the result is checked before use.
        unsafe {
            let mut pwd: libc::passwd = std::mem::zeroed();
            let mut buf = vec![0 as libc::c_char; 16384];
            let mut result: *mut libc::passwd = std::ptr::null_mut();
            let rc = libc::getpwuid_r(
                libc::getuid(),
                &mut pwd,
                buf.as_mut_ptr(),
                buf.len(),
                &mut result,
            );
            if rc != 0 || result.is_null() || pwd.pw_name.is_null() {
                return "?".to_string();
            }
            blaze_util::string_encoding::latin1_decode(
                std::ffi::CStr::from_ptr(pwd.pw_name).to_bytes(),
            )
            .into_owned()
        }
    }

    /// `DefaultProxySelector.socksProxyVersion()`: `NetProperties.getInteger("socksProxyVersion",
    /// 5)` (the JDK's `conf/net.properties` does not set it).
    // Java: sun/net/spi/DefaultProxySelector.java:101 DefaultProxySelector.socksProxyVersion (JDK 25.0.1)
    pub fn socks_proxy_version(&self) -> i32 {
        // Integer.getInteger semantics: a value that does not parse gives the default.
        self.net_property("socksProxyVersion")
            .and_then(|v| v.trim().parse::<i32>().ok())
            .unwrap_or(5)
    }

    /// `Authenticator.requestPasswordAuthentication` for a proxy.
    fn request_password_authentication(&self) -> Option<PasswordAuthentication> {
        self.default_authenticator.lock().unwrap().clone()
    }

    /// `setPreemptiveProxyAuthentication`: an earlier successful answer for this proxy, with its
    /// value for the request to `request_uri` with `method` (Digest counts one more use).
    // Java: sun/net/www/protocol/http/HttpURLConnection.java:2057 HttpURLConnection.setPreemptiveProxyAuthentication (JDK 25.0.1)
    pub fn preemptive_proxy_authentication(
        &self,
        proxy_host: &str,
        proxy_port: i32,
        request_uri: &str,
        method: &str,
    ) -> Option<AuthenticationInfo> {
        let pauth = self
            .auth_cache
            .lock()
            .unwrap()
            .by_server
            .get(&(proxy_host.to_string(), proxy_port))
            .cloned()?;
        // Basic and Digest both support preemptive authorization; NTLM does not, and
        // `add_to_cache` never files it here.
        match &pauth.digest {
            None => Some(pauth),
            Some(digest) => {
                let value = digest
                    .get_header_value(self.digest_statics(), request_uri, method)
                    .unwrap_or_else(|| {
                        unreachable!(
                            "a cached Digest answer passed validateDigest and computeDigest when \
                             it was made"
                        )
                    });
                Some(pauth.with_header_value(value))
            }
        }
    }

    /// `AuthenticationInfo.addToCache`. An NTLM answer is kept only when `jdk.ntlm.cache`
    /// allows (`useAuthCache`), and only by realm: it cannot be sent before the proxy asks
    /// (`supportsPreemptiveAuthorization` is false).
    // Java: sun/net/www/protocol/http/AuthenticationInfo.java:366 AuthenticationInfo.addToCache (JDK 25.0.1)
    // Java: sun/net/www/protocol/http/ntlm/NTLMAuthentication.java:167 NTLMAuthentication.useAuthCache (JDK 25.0.1)
    pub fn add_to_cache(&self, info: &AuthenticationInfo) {
        let ntlm = info.scheme == AuthScheme::Ntlm;
        if ntlm && !self.ntlm_statics().ntlm_cache {
            return;
        }
        let mut cache = self.auth_cache.lock().unwrap();
        cache.by_realm.insert(
            (
                info.host.clone(),
                info.port,
                info.realm.clone(),
                info.scheme,
            ),
            info.clone(),
        );
        if !ntlm {
            cache
                .by_server
                .insert((info.host.clone(), info.port), info.clone());
        }
    }

    /// The second stage of an NTLM exchange (`doingNTLMp2ndStage`): the NTLM answer `info`
    /// answers `raw`, the first `Proxy-Authenticate` value of the 407 that followed it (after
    /// [`filter_ntlm_responses`]), normally the proxy's type 2 message. `Ok(None)` when the
    /// answer cannot be computed; the request then fails with "Authentication failure". `Err`
    /// for an unchecked exception: a 407 without `Proxy-Authenticate` (`raw` null), or a type 2
    /// that is not base64.
    // Java: sun/net/www/protocol/http/HttpURLConnection.java:1478 HttpURLConnection.getInputStream0 (JDK 25.0.1)
    // Java: sun/net/www/protocol/http/HttpURLConnection.java:1944 HttpURLConnection.doTunneling0 (JDK 25.0.1)
    pub fn ntlm_second_stage(
        &self,
        info: &AuthenticationInfo,
        raw: Option<&str>,
    ) -> Result<Option<AuthenticationInfo>, JavaUnchecked> {
        let ntlm = info
            .ntlm
            .as_ref()
            .expect("the NTLM second stage follows an NTLM answer");
        let Some(raw) = raw else {
            // `setHeaders` takes `raw.length()` of the null header value. The message is the
            // JVM's text for it, as recorded (tests/data/proxy/http-407ntlm-noheader/stderr.txt).
            // Java: sun/net/www/protocol/http/ntlm/NTLMAuthentication.java:209 NTLMAuthentication.setHeaders (JDK 25.0.1)
            return Err(JavaUnchecked {
                class: JavaUnchecked::NULL_POINTER,
                message: "Cannot invoke \"String.length()\" because \"<parameter3>\" is null"
                    .to_string(),
            });
        };
        Ok(ntlm.set_headers(raw)?.map(|v| info.with_header_value(v)))
    }

    /// `AuthenticationInfo.removeFromCache`.
    fn remove_from_cache(&self, info: &AuthenticationInfo) {
        let mut cache = self.auth_cache.lock().unwrap();
        let realm_key = (
            info.host.clone(),
            info.port,
            info.realm.clone(),
            info.scheme,
        );
        if cache.by_realm.get(&realm_key) == Some(info) {
            cache.by_realm.remove(&realm_key);
        }
        let server_key = (info.host.clone(), info.port);
        if cache.by_server.get(&server_key) == Some(info) {
            cache.by_server.remove(&server_key);
        }
    }

    /// `HttpURLConnection.resetProxyAuthentication`: after a 407, the answer to send next for
    /// the request to `request_uri` with `method`, or `None`. A Digest answer whose nonce the
    /// proxy calls stale is sent again with the new nonce; otherwise the answer just sent leaves
    /// the cache (not NTLM's) and the 407's challenges are answered anew
    /// ([`Self::get_http_proxy_authentication`]).
    // Java: sun/net/www/protocol/http/HttpURLConnection.java:1792 HttpURLConnection.resetProxyAuthentication (JDK 25.0.1)
    #[allow(clippy::too_many_arguments)]
    pub fn reset_proxy_authentication(
        &self,
        proxy_authentication: Option<&AuthenticationInfo>,
        challenges: &[String],
        proxy_host: &str,
        proxy_port: i32,
        tunnel: bool,
        request_uri: &str,
        method: &str,
    ) -> Result<Option<AuthenticationInfo>, AuthError> {
        let selected = self.authentication_header(challenges, tunnel);
        if let Some(info) = proxy_authentication
            && info.scheme != AuthScheme::Ntlm
        {
            // `isAuthorizationStale(auth.raw())`: Basic never is; no chosen challenge gives a
            // null raw header, in which nothing is found.
            let stale = match (&info.digest, &selected) {
                (Some(digest), Some((_, raw))) => digest.is_authorization_stale(raw),
                _ => false,
            };
            if stale {
                // A stale nonce: the same credentials answer the new nonce.
                let digest = info.digest.as_ref().expect("only Digest goes stale");
                let value = digest
                    .get_header_value(self.digest_statics(), request_uri, method)
                    .unwrap_or_else(|| {
                        unreachable!(
                            "a Digest answer that was sent passed validateDigest and \
                             computeDigest"
                        )
                    });
                return Ok(Some(info.with_header_value(value)));
            }
            self.remove_from_cache(info);
        }
        self.proxy_authentication_for(selected, proxy_host, proxy_port, request_uri, method)
    }

    /// `new AuthenticationHeader("Proxy-Authenticate", responses, ..., disabledSchemes)`: the
    /// challenge to answer, if any. `tunnel` selects the disabled-scheme list (`CONNECT` or a
    /// request through the proxy).
    fn authentication_header(
        &self,
        challenges: &[String],
        tunnel: bool,
    ) -> Option<(AuthScheme, Challenge)> {
        let statics = self.statics();
        let disabled = if tunnel {
            &statics.disabled_tunneling_schemes
        } else {
            &statics.disabled_proxying_schemes
        };
        select_challenge(challenges, disabled)
    }

    /// `HttpURLConnection.getHttpProxyAuthentication`: the answer to a 407 from the proxy at
    /// `proxy_host:proxy_port` for the request to `request_uri` with `method`, or `None` when the
    /// JDK has none (no usable challenge, no credentials, a Digest it cannot compute). An error
    /// is the JDK's IOException (a NUL in NTLM credentials) or an unchecked exception thrown by
    /// `setHeaders`.
    pub fn get_http_proxy_authentication(
        &self,
        challenges: &[String],
        proxy_host: &str,
        proxy_port: i32,
        tunnel: bool,
        request_uri: &str,
        method: &str,
    ) -> Result<Option<AuthenticationInfo>, AuthError> {
        let selected = self.authentication_header(challenges, tunnel);
        self.proxy_authentication_for(selected, proxy_host, proxy_port, request_uri, method)
    }

    // Java: sun/net/www/protocol/http/HttpURLConnection.java:2086 HttpURLConnection.getHttpProxyAuthentication (JDK 25.0.1)
    fn proxy_authentication_for(
        &self,
        selected: Option<(AuthScheme, Challenge)>,
        proxy_host: &str,
        proxy_port: i32,
        request_uri: &str,
        method: &str,
    ) -> Result<Option<AuthenticationInfo>, AuthError> {
        let Some((scheme, challenge)) = selected else {
            return Ok(None);
        };
        let realm = challenge.find_value("realm").unwrap_or("").to_string();
        let cached = self
            .auth_cache
            .lock()
            .unwrap()
            .by_realm
            .get(&(proxy_host.to_string(), proxy_port, realm.clone(), scheme))
            .cloned();
        let ret = match cached {
            Some(cached) => cached,
            None => match self
                .new_proxy_authentication(scheme, &challenge, proxy_host, proxy_port, realm)?
            {
                Some(ret) => ret,
                None => return Ok(None),
            },
        };
        // `ret.setHeaders(this, p, raw)`; when it fails there is no answer.
        Ok(match (&ret.digest, &ret.ntlm) {
            (Some(digest), _) => digest
                .set_headers(self.digest_statics(), &challenge, request_uri, method)?
                .map(|value| ret.with_header_value(value)),
            (None, Some(ntlm)) => ntlm
                .set_headers(&challenge.raw)?
                .map(|value| ret.with_header_value(value)),
            // BasicAuthentication.setHeaders: its fixed value, always true.
            (None, None) => Some(ret),
        })
    }

    /// The new answer object for a challenge with nothing cached for its realm, or `None` when
    /// the `Authenticator` gives no credentials (recorded: then the JDK sends nothing).
    fn new_proxy_authentication(
        &self,
        scheme: AuthScheme,
        challenge: &Challenge,
        proxy_host: &str,
        proxy_port: i32,
        realm: String,
    ) -> Result<Option<AuthenticationInfo>, IoException> {
        Ok(match scheme {
            AuthScheme::Basic => {
                let Some(pw) = self.request_password_authentication() else {
                    return Ok(None);
                };
                let is_utf8 = challenge
                    .find_value("charset")
                    .is_some_and(|c| c.eq_ignore_ascii_case("UTF-8"));
                Some(AuthenticationInfo {
                    scheme,
                    host: proxy_host.to_string(),
                    port: proxy_port,
                    realm,
                    header_value: basic_header_value(&pw, is_utf8),
                    digest: None,
                    ntlm: None,
                })
            }
            AuthScheme::Digest => {
                let Some(pw) = self.request_password_authentication() else {
                    return Ok(None);
                };
                // `authhdr.scheme()`: the scheme name as HeaderParser keeps it (lower case).
                let digest = DigestAuthentication::new(
                    realm.clone(),
                    challenge.scheme.clone(),
                    pw,
                    DigestParameters::new(),
                );
                Some(AuthenticationInfo {
                    scheme,
                    host: proxy_host.to_string(),
                    port: proxy_port,
                    realm,
                    header_value: String::new(),
                    digest: Some(Arc::new(digest)),
                    ntlm: None,
                })
            }
            // `NTLMAuthenticationProxy.supported` (the class is there) without transparent
            // authentication (`supportsTransparentAuth` is false off Windows): the
            // `Authenticator`'s credentials, checked for NUL characters, or no answer. The
            // object's realm is empty whatever the challenge says.
            // Java: sun/net/www/protocol/http/HttpURLConnection.java:2153 HttpURLConnection.getHttpProxyAuthentication (JDK 25.0.1)
            // Java: sun/net/www/protocol/http/ntlm/NTLMAuthentication.java:156 NTLMAuthentication.<init> (JDK 25.0.1)
            AuthScheme::Ntlm => {
                let Some(pw) = self.request_password_authentication() else {
                    return Ok(None);
                };
                validate_ntlm_credentials(&pw)?;
                Some(AuthenticationInfo {
                    scheme,
                    host: proxy_host.to_string(),
                    port: proxy_port,
                    realm: String::new(),
                    header_value: String::new(),
                    digest: None,
                    ntlm: Some(Arc::new(NtlmAuthentication::new(self, &pw))),
                })
            }
            AuthScheme::Negotiate | AuthScheme::Kerberos => {
                unreachable!("select_challenge does not return {scheme:?}")
            }
        })
    }
}

/// The UTF-16 units of the String JNI's `NewStringUTF` makes of `bytes` (modified UTF-8 by the
/// JNI specification), as the JVM of the oracle makes it. The String gets one unit for each byte
/// that is not a continuation byte (`10xxxxxx`); the units are read from the start, and reading
/// stops when there are that many: one byte below 0x80; two bytes `110xxxxx 10xxxxxx` (`C0 80` is
/// U+0000); three bytes `1110xxxx 10xxxxxx 10xxxxxx` (a surrogate is one unit of its own); any
/// other byte is one unit of its own value. A continuation byte that is read as a unit of its own
/// therefore pushes the last bytes out of the String.
///
/// PORT: the native `getLocalHostName` and HotSpot's decoder have no Java source here; this
/// follows the recordings `http-407ntlm2-host-*` (oracle, 2026-12-22), which pin:
/// - a lead byte without its continuation bytes is its own value: 0xE9 before ASCII (`-latin1`:
///   "hést" sent), 0xE2 at the end (`-cut`: "hstâ" sent);
/// - `C3 A9` is U+00E9 (`-utf8-hosts`: "hést" sent, found through a hosts entry; `-utf8`: the
///   lookup of the machine's name fails);
/// - a lone continuation byte is its own value and the name loses its last byte (`68 80 73 74`
///   gives "h\u{80}s": `-cont-trunc`, found through a hosts entry; `-cont` and `-cont-hosts`:
///   "localhost");
/// - a lead byte from 0xF0 and the bytes after it are their own values, and the name loses as
///   many bytes as follow the lead (`68 F0 9F 98 80 73 74` gives "h\u{f0}\u{9f}\u{98}":
///   `-four-trunc`; `-four` and `-four-hosts`: "localhost").
///
/// Only the outcome "localhost" is recorded for three bytes `E2 82 AC` (`-euro`), a surrogate
/// `ED A0 80` (`-surrogate`) and `C0 80` (`-nul`); their units here are the specification's. Not
/// recorded: three bytes whose third is not a continuation byte (read as the lead's own value).
fn new_string_utf(bytes: &[u8]) -> Vec<u16> {
    let length = bytes.iter().filter(|&&b| b & 0xC0 != 0x80).count();
    let cont = |i: usize| bytes.get(i).is_some_and(|&b| b & 0xC0 == 0x80);
    let mut units = Vec::with_capacity(length);
    let mut i = 0;
    while units.len() < length {
        let b = bytes[i];
        if b & 0xE0 == 0xC0 && cont(i + 1) {
            units.push((u16::from(b & 0x1F) << 6) | u16::from(bytes[i + 1] & 0x3F));
            i += 2;
        } else if b & 0xF0 == 0xE0 && cont(i + 1) && cont(i + 2) {
            units.push(
                (u16::from(b & 0x0F) << 12)
                    | (u16::from(bytes[i + 1] & 0x3F) << 6)
                    | u16::from(bytes[i + 2] & 0x3F),
            );
            i += 3;
        } else {
            units.push(u16::from(b));
            i += 1;
        }
    }
    units
}

/// Whether the system resolver finds `host` (the lookup bytes of a host name), asked with
/// `getaddrinfo` and the hints Rust's `ToSocketAddrs` gives (any family, stream sockets).
fn host_name_resolves(host: &[u8]) -> bool {
    let Ok(host) = std::ffi::CString::new(host) else {
        return false;
    };
    // SAFETY: a zeroed addrinfo is a valid hints value (no flags, no family restriction).
    let mut hints: libc::addrinfo = unsafe { std::mem::zeroed() };
    hints.ai_family = libc::AF_UNSPEC;
    hints.ai_socktype = libc::SOCK_STREAM;
    let mut res: *mut libc::addrinfo = std::ptr::null_mut();
    // SAFETY: `host` is a NUL-terminated string, `hints` and `res` are valid for the call, and a
    // result list is freed once.
    unsafe {
        let rc = libc::getaddrinfo(host.as_ptr(), std::ptr::null(), &hints, &mut res);
        if rc != 0 {
            return false;
        }
        let found = !res.is_null();
        libc::freeaddrinfo(res);
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The decoding of a host name: modified UTF-8, and a byte that starts no sequence as its
    /// own unit (the recorded `h\xe9st`).
    #[test]
    fn new_string_utf_decodes_host_names_as_recorded() {
        assert_eq!(
            new_string_utf(b"h\xe9st"),
            "hést".encode_utf16().collect::<Vec<_>>()
        );
        assert_eq!(
            new_string_utf(b"h\xc3\xa9st"),
            "hést".encode_utf16().collect::<Vec<_>>()
        );
        assert_eq!(
            new_string_utf(b"h\xe2\x82\xacst"),
            "h€st".encode_utf16().collect::<Vec<_>>()
        );
        assert_eq!(
            new_string_utf(b"h\xed\xa0\x80st"),
            vec![0x68, 0xD800, 0x73, 0x74]
        );
        assert_eq!(new_string_utf(b"h\xc0\x80st"), vec![0x68, 0, 0x73, 0x74]);
        assert_eq!(new_string_utf(b"hst\xe2"), vec![0x68, 0x73, 0x74, 0xE2]);
        assert_eq!(new_string_utf(b"h\x80st"), vec![0x68, 0x80, 0x73]);
        assert_eq!(
            new_string_utf(b"h\xf0\x9f\x98\x80st"),
            vec![0x68, 0xF0, 0x9F, 0x98]
        );
    }

    /// `encode` with charset=UTF-8 hashes the NFC form: the inputs and the JDK's NFC of them
    /// (scripts/jdk-probe `nfc` on the oracle's JDK 25.0.2, 2026-12-22): a composition, a
    /// reordering of combining marks before composing, and a Hangul syllable.
    #[test]
    fn encode_with_utf8_hashes_the_nfc_form() {
        use sha2::Digest as _;
        let md: fn(&[u8]) -> Vec<u8> = |b| sha2::Sha256::digest(b).to_vec();
        let hex = |b: &[u8]| -> String { md(b).iter().map(|x| format!("{x:02x}")).collect() };
        for (input, jdk) in [
            ("e\u{301}user", "\u{e9}user"),
            ("a\u{301}\u{323}user", "\u{1ea1}\u{301}user"),
            ("\u{1100}\u{1161}\u{11a8}", "\u{ac01}"),
        ] {
            assert_eq!(
                encode(input, None, md, true),
                hex(jdk.as_bytes()),
                "{input:?}"
            );
        }
        // The password is not normalised.
        assert_eq!(
            encode("u:", Some("e\u{301}"), md, true),
            hex("u:e\u{301}".as_bytes())
        );
    }

    /// The NFC tables are of Unicode 18.0.0 (the declared deviation in `encode`; the JDK's are
    /// of 16.0). With a character new in 17 or 18 the JDK's NFC differs, for example (the same
    /// probe): `e\u{301}\u{323}\u{1acf}\u{323}\u{301}\u{e9}` gives
    /// `\u{1eb9}\u{301}\u{1acf}\u{323}\u{301}\u{e9}`, `\u{5d1}\u{5bc}\u{5b0}\u{5c8}\u{5b0}\u{5bc}\u{fb31}`
    /// gives `\u{5d1}\u{5b0}\u{5bc}\u{5c8}\u{5b0}\u{5bc}\u{5d1}\u{5bc}`, and
    /// `\u{627}\u{654}\u{64e}\u{10efa}\u{655}\u{650}\u{623}` gives
    /// `\u{623}\u{64e}\u{10efa}\u{650}\u{655}\u{623}`.
    #[test]
    fn nfc_tables_are_of_unicode_18() {
        assert_eq!(unicode_normalization::UNICODE_VERSION, (18, 0, 0));
    }

    #[test]
    fn challenge_parameters_are_found_ignoring_case() {
        let c = parse_challenge(r#"Basic realm="a, b", Charset="UTF-8""#);
        assert_eq!(c.scheme, "basic");
        assert_eq!(c.find_value("realm"), Some("a, b"));
        assert_eq!(c.find_value("charset"), Some("UTF-8"));
        let c = parse_challenge("NTLM");
        assert_eq!(c.scheme, "ntlm");
        assert!(c.params.is_empty());
    }

    #[test]
    fn disabled_schemes_come_from_net_properties_until_the_property_is_set() {
        let s = JvmNetState::new();
        s.http_url_connection_class_init();
        assert!(s.statics().disabled_tunneling_schemes.contains("basic"));
        assert!(s.statics().disabled_proxying_schemes.is_empty());
        // Too late: the statics are read once.
        s.install_proxy_authenticator("u", "p");
        assert!(s.statics().disabled_tunneling_schemes.contains("basic"));

        let s = JvmNetState::new();
        s.install_proxy_authenticator("u", "p");
        s.http_url_connection_class_init();
        assert!(s.statics().disabled_tunneling_schemes.is_empty());
    }

    #[test]
    fn the_first_credentials_win() {
        let s = JvmNetState::new();
        s.install_proxy_authenticator("first", "1");
        s.install_proxy_authenticator("second", "2");
        let a = s
            .get_http_proxy_authentication(
                &["Basic realm=\"r\"".into()],
                "h",
                1,
                false,
                "http://o/f",
                "GET",
            )
            .unwrap()
            .unwrap();
        assert_eq!(a.header_value(), "Basic Zmlyc3Q6MQ==");
    }

    fn digest_parameters(cnonce: &str) -> DigestParameters {
        let mut p = DigestParameters::new();
        p.cnonce = cnonce.to_string();
        p
    }

    fn challenge(raw: &str) -> Challenge {
        parse_challenge(raw)
    }

    const DIGEST256: &str = "Digest realm=\"blaze-proxy\", nonce=\"0123456789abcdef\", \
                             qop=\"auth\", algorithm=SHA-256";

    /// The response of the oracle's Digest answers, from the cnonce each carries (recordings
    /// tests/data/proxy/http-407digest256/02-c2.req and https-407digest256/02-c2.req).
    #[test]
    fn digest_response_is_the_oracles_for_its_cnonce() {
        let pw = PasswordAuthentication {
            user_name: "user".into(),
            password: "pass".into(),
        };
        let statics = JvmNetState::new();
        let statics = statics.digest_statics();
        for (method, uri, cnonce, response) in [
            (
                "GET",
                "http://origin.example/f",
                "HDDHMNKDGOHAFKHOLDANCPGPDABPIBEOOEOADFAL",
                "af10ba2ba3030b88fe8f547a1c5217a70e22169947a70348d36f76b3066e8f22",
            ),
            (
                "CONNECT",
                "origin.example:443",
                "PHJHPCGHDLKGAEBBEIFHEFHGJBNDCCLDJMKFJBGM",
                "754b0d0bc95312ca8a5cbe4f69231845a900423afa6f66ce4e2d2d2601f84612",
            ),
        ] {
            let d = DigestAuthentication::new(
                "blaze-proxy".into(),
                "digest".into(),
                pw.clone(),
                digest_parameters(cnonce),
            );
            let c = challenge(DIGEST256);
            {
                let mut p = d.params.lock().unwrap();
                p.set_nonce(c.find_value("nonce")).unwrap();
                p.set_qop(c.find_value("qop"));
                p.charset = Some("ISO_8859_1".into());
                assert!(set_algorithm_names(&c, &mut p));
            }
            *d.auth_method.lock().unwrap() = "Digest".into();
            let value = d.get_header_value(statics, uri, method).unwrap();
            assert_eq!(
                value,
                format!(
                    "Digest username=\"user\", realm=\"blaze-proxy\", nonce=\"0123456789abcdef\", \
                     nc=00000001, uri=\"{uri}\", response=\"{response}\", algorithm=SHA-256, \
                     cnonce=\"{cnonce}\", qop=auth"
                )
            );
        }
    }

    /// MD5 and SHA-1 are disabled in the oracle's JDK: no answer (recordings https-407digest,
    /// http-407digest: nothing is sent).
    #[test]
    fn digest_with_a_disabled_algorithm_gives_no_answer() {
        let s = JvmNetState::new();
        s.install_proxy_authenticator("user", "pass");
        for algorithm in ["MD5", "md5-sess", "SHA-1", "SHA"] {
            let raw =
                format!("Digest realm=\"r\", nonce=\"n\", qop=\"auth\", algorithm={algorithm}");
            assert_eq!(
                s.get_http_proxy_authentication(&[raw], "h", 1, true, "o:443", "CONNECT")
                    .unwrap(),
                None,
                "{algorithm}"
            );
        }
        // No algorithm: MD5, the default of RFC 2069.
        assert_eq!(
            s.get_http_proxy_authentication(
                &["Digest realm=\"r\", nonce=\"n\"".into()],
                "h",
                1,
                true,
                "o:443",
                "CONNECT"
            )
            .unwrap(),
            None
        );
    }

    #[test]
    fn digest_algorithm_names() {
        let names = |a: &str| {
            let mut p = digest_parameters("C");
            let ok = set_algorithm_names(
                &challenge(&format!("Digest nonce=\"n\", algorithm={a}")),
                &mut p,
            );
            (ok, p.algorithm, p.digest_name)
        };
        assert_eq!(
            names("sha-256-sess"),
            (true, Some("SHA-256-sess".into()), Some("SHA-256".into()))
        );
        assert_eq!(
            names("SHA-512-256"),
            (true, Some("SHA-512-256".into()), Some("SHA-512/256".into()))
        );
        assert_eq!(
            names("SHA256"),
            (true, Some("SHA256".into()), Some("SHA-256".into()))
        );
        assert_eq!(
            names("2.16.840.1.101.3.4.2.1"),
            (
                true,
                Some("2.16.840.1.101.3.4.2.1".into()),
                Some("SHA-256".into())
            )
        );
        assert_eq!(names("FOO"), (false, None, None));
    }

    /// A cnonce serves five requests, then a new one is made (recording
    /// https-407digest256-ok: nc 1 to 5 share one, nc 6 to 8 the next).
    #[test]
    fn a_cnonce_serves_five_requests() {
        let mut p = DigestParameters::new();
        let first = p.get_cnonce();
        assert_eq!(first.len(), CNONCE_LEN);
        assert!(first.bytes().all(|b| (b'A'..=b'P').contains(&b)));
        for _ in 0..4 {
            assert_eq!(p.get_cnonce(), first);
        }
        assert_ne!(p.get_cnonce(), first);
    }

    /// `stale=true` with a new nonce: the same answer goes again with the new nonce and a
    /// restarted count.
    #[test]
    fn a_stale_nonce_is_taken_over() {
        let d = DigestAuthentication::new(
            "r".into(),
            "digest".into(),
            PasswordAuthentication {
                user_name: "u".into(),
                password: "p".into(),
            },
            digest_parameters("C"),
        );
        d.params.lock().unwrap().set_nonce(Some("old")).unwrap();
        d.params.lock().unwrap().nc_count = 3;
        assert!(!d.is_authorization_stale(&challenge("Digest nonce=\"new\"")));
        assert!(!d.is_authorization_stale(&challenge("Digest stale=TRUE, nonce=\"new\"")));
        assert!(!d.is_authorization_stale(&challenge("Digest stale=true, nonce=\"\"")));
        assert_eq!(d.params.lock().unwrap().nc_count, 3);
        assert!(d.is_authorization_stale(&challenge("Digest stale=true, nonce=\"new\"")));
        let p = d.params.lock().unwrap();
        assert_eq!(p.nonce.as_deref(), Some("new"));
        assert_eq!(p.nc_count, 0);
    }

    #[test]
    fn basic_is_latin1_or_utf8_by_charset() {
        let pw = PasswordAuthentication {
            user_name: "é中".into(),
            password: "pé".into(),
        };
        // Recorded (tests/data/proxy/https-enc-raw, https-enc-raw-utf8).
        assert_eq!(basic_header_value(&pw, false), "Basic 6T86cOk=");
        assert_eq!(basic_header_value(&pw, true), "Basic w6nkuK06cMOp");
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// RFC 2202 §2, the seven HMAC-MD5 test cases (case 5's full 16-byte digest).
    #[test]
    fn hmac_md5_rfc_2202_test_cases() {
        let cases: [(Vec<u8>, Vec<u8>, &str); 7] = [
            (
                vec![0x0b; 16],
                b"Hi There".to_vec(),
                "9294727a3638bb1c13f48ef8158bfc9d",
            ),
            (
                b"Jefe".to_vec(),
                b"what do ya want for nothing?".to_vec(),
                "750c783e6ab0b503eaa86e310a5db738",
            ),
            (
                vec![0xaa; 16],
                vec![0xdd; 50],
                "56be34521d144c88dbb8c733f0e8b3f6",
            ),
            (
                (1..=25).collect(),
                vec![0xcd; 50],
                "697eaf0aca3a3aea3a75164746ffaa79",
            ),
            (
                vec![0x0c; 16],
                b"Test With Truncation".to_vec(),
                "56461ef2342edc00f9bab995690efd4c",
            ),
            (
                vec![0xaa; 80],
                b"Test Using Larger Than Block-Size Key - Hash Key First".to_vec(),
                "6b1ab7fe4bd7bf8f0b62e6ce61b9d0cd",
            ),
            (
                vec![0xaa; 80],
                b"Test Using Larger Than Block-Size Key and Larger Than One Block-Size Data"
                    .to_vec(),
                "6f630fad67cda0ee1fb1f562db3aa53e",
            ),
        ];
        for (i, (key, data, expected)) in cases.iter().enumerate() {
            assert_eq!(hex(&hmac_md5(key, data)), *expected, "test case {}", i + 1);
        }
    }

    /// The challenges `scripts/proxy/fake-proxy` sends as its schemes `ntlm2` (Unicode, with
    /// target information) and `ntlm2oem` (OEM, without).
    const NTLM2: &str = "TlRMTVNTUAACAAAACgAKADAAAAAFgoEAASNFZ4mrze8AAAAAAAAAABIAEgA6AAAAQgBMAEEAWgBFAAIACgBCAEwAQQBaAEUAAAAAAA==";
    const NTLM2OEM: &str =
        "TlRMTVNTUAACAAAABQAFADAAAAAGAgAAASNFZ4mrze8AAAAAAAAAAAAAAAA1AAAAQkxBWkU=";

    fn b64(s: &str) -> Vec<u8> {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD.decode(s).unwrap()
    }

    /// The `NTLM ` message of the `Proxy-Authorization` line of a recorded request.
    fn recorded_ntlm_message(scenario: &str, request: &str) -> Vec<u8> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data/proxy")
            .join(scenario)
            .join(request);
        let text = String::from_utf8(std::fs::read(&path).unwrap()).unwrap();
        let line = text
            .lines()
            .find(|l| {
                l.to_ascii_lowercase()
                    .starts_with("proxy-authorization: ntlm ")
            })
            .unwrap_or_else(|| panic!("no NTLM answer in {}", path.display()));
        b64(&line["Proxy-Authorization: NTLM ".len()..])
    }

    fn security_buffer(msg: &[u8], offset: usize) -> &[u8] {
        let len = u16::from_le_bytes([msg[offset], msg[offset + 1]]) as usize;
        let pos = u32::from_le_bytes(msg[offset + 4..offset + 8].try_into().unwrap()) as usize;
        &msg[pos..pos + len]
    }

    fn ntlm_client(user_name: &str, password: &str) -> NtlmAuthentication {
        let state = JvmNetState::new();
        state.set_local_host_name("blazehost");
        NtlmAuthentication::new(
            &state,
            &PasswordAuthentication {
                user_name: user_name.into(),
                password: password.into(),
            },
        )
    }

    /// Recorded (tests/data/proxy/http-407ntlm2-ok, 02-c2.req): the type 1 message is fixed.
    #[test]
    fn ntlm_type1_is_the_oracle_s() {
        let c = ntlm_client("user", "pass");
        assert_eq!(
            c.type1(),
            recorded_ntlm_message("http-407ntlm2-ok", "02-c2.req")
        );
        assert_eq!(
            c.set_headers("NTLM").unwrap().unwrap(),
            "NTLM TlRMTVNTUAABAAAAB4IIAAAAAAAAAAAAAAAAAAAAAAA="
        );
    }

    /// The oracle's type 3 messages, byte for byte, given the client challenge and the time the
    /// oracle used: the client challenge is the last 8 bytes of the LMv2 response, the time is
    /// in the NTLMv2 blob (MS-NLMP §2.2.2.4, §2.2.2.7). Unicode with target information, OEM
    /// without, and a user name with a domain (`blaze%5Cuser` in the proxy URL).
    #[test]
    fn ntlm_type3_is_the_oracle_s_for_its_nonce_and_time() {
        for (scenario, user, challenge) in [
            ("http-407ntlm2-ok", "user", NTLM2),
            ("https-407ntlm2-ok", "user", NTLM2),
            ("http-407ntlm2oem-ok", "user", NTLM2OEM),
            ("http-407ntlm2-domain", "blaze\\user", NTLM2),
        ] {
            let recorded = recorded_ntlm_message(scenario, "03-c2.req");
            let lm = security_buffer(&recorded, 12);
            let nt = security_buffer(&recorded, 20);
            let nonce: [u8; 8] = lm[16..24].try_into().unwrap();
            let filetime = u64::from_le_bytes(nt[16 + 8..16 + 16].try_into().unwrap());
            assert_eq!(filetime % 10_000, 0, "{scenario}");
            let millis = (filetime / 10_000) as i64 - 11_644_473_600_000;
            let c = ntlm_client(user, "pass");
            assert_eq!(
                hex(&c.type3(&b64(challenge), &nonce, millis).unwrap()),
                hex(&recorded),
                "{scenario}"
            );
        }
    }

    #[test]
    fn ntlm_user_name_with_a_domain() {
        let c = ntlm_client("blaze\\a\\b", "p");
        assert_eq!((c.username.as_str(), c.domain.as_str()), ("a\\b", "BLAZE"));
        let c = ntlm_client("user", "p");
        assert_eq!((c.username.as_str(), c.domain.as_str()), ("user", ""));
        let state = JvmNetState::new();
        state.put_property_if_absent("http.auth.ntlm.domain", "Dom");
        state.set_local_host_name("h");
        let pw = PasswordAuthentication {
            user_name: "user".into(),
            password: "p".into(),
        };
        let c = NtlmAuthentication::new(&state, &pw);
        // `http.auth.ntlm.domain` is taken as it is (no upper case).
        assert_eq!(c.domain, "Dom");
    }

    /// A type 2 message shorter than 24 bytes cannot be read (no flags); from 24 bytes on, a
    /// challenge that runs past the end is filled with zeros, as `Arrays.copyOfRange` does.
    #[test]
    fn ntlm_type2_reads_follow_the_jdk() {
        let c = ntlm_client("user", "pass");
        let type2 = b64(NTLM2OEM);
        assert!(c.type3(&type2[..23], &[0; 8], 0).is_err());
        let short = &type2[..24];
        let msg = c.type3(short, &[0; 8], 0).unwrap();
        // OEM bit and NTLM bit from the flags at 20.
        assert_eq!(&msg[60..64], &0x0008_8202u32.to_le_bytes());
        // Target information flagged but its buffer past the end: no answer.
        let mut bad = b64(NTLM2);
        bad[44..48].copy_from_slice(&1000u32.to_le_bytes());
        assert!(c.type3(&bad, &[0; 8], 0).is_err());
        assert_eq!(c.set_headers(&format!("NTLM {}", "QUFB")), Ok(None));
    }

    #[test]
    fn ntlm_version_property() {
        assert_eq!(
            ntlm_version(None),
            NtlmVersion {
                write_lm: true,
                write_ntlm: true
            }
        );
        assert_eq!(
            ntlm_version(Some("LMv2")),
            NtlmVersion {
                write_lm: true,
                write_ntlm: false
            }
        );
        assert_eq!(
            ntlm_version(Some("NTLMv2")),
            NtlmVersion {
                write_lm: false,
                write_ntlm: true
            }
        );
        // An unknown name falls back to the default.
        assert_eq!(
            ntlm_version(Some("ntlmv2")),
            NtlmVersion {
                write_lm: true,
                write_ntlm: true
            }
        );
    }

    #[test]
    fn ntlm_responses_filter_bare_negotiate_only_beside_ntlm_data() {
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            filter_ntlm_responses(v(&["Negotiate", "NTLM abc", "kerberos", "Basic realm=r"])),
            v(&["NTLM abc", "Basic realm=r"])
        );
        assert_eq!(
            filter_ntlm_responses(v(&["Negotiate", "NTLM"])),
            v(&["Negotiate", "NTLM"])
        );
    }

    /// An NTLM answer is cached by realm only: it is never sent before the proxy asks.
    #[test]
    fn ntlm_answer_is_not_preemptive() {
        let s = JvmNetState::new();
        s.install_proxy_authenticator("user", "pass");
        s.set_local_host_name("h");
        let a = s
            .get_http_proxy_authentication(&["NTLM".into()], "p", 1, true, "o:443", "CONNECT")
            .unwrap()
            .unwrap();
        assert!(a.is_ntlm());
        assert_eq!(
            a.header_value(),
            "NTLM TlRMTVNTUAABAAAAB4IIAAAAAAAAAAAAAAAAAAAAAAA="
        );
        s.add_to_cache(&a);
        assert_eq!(
            s.preemptive_proxy_authentication("p", 1, "o:443", "CONNECT"),
            None
        );
        // The cached object answers the next challenge of its realm.
        let b = s
            .get_http_proxy_authentication(&["NTLM".into()], "p", 1, true, "o:443", "CONNECT")
            .unwrap()
            .unwrap();
        assert_eq!(a, b);
        let t3 = s
            .ntlm_second_stage(&b, Some(&format!("NTLM {NTLM2}")))
            .unwrap()
            .unwrap();
        assert!(t3.header_value().starts_with("NTLM TlRMTVNTUAADAAAA"));
    }

    #[test]
    fn ntlm_credentials_with_nul_are_refused() {
        for (user, pass, message) in [
            ("u", "p\0", "NUL character not allowed in NTLM password"),
            (
                "u\0",
                "p",
                "NUL character not allowed in NTLM username or domain",
            ),
        ] {
            let s = JvmNetState::new();
            s.install_proxy_authenticator(user, pass);
            let e = s
                .get_http_proxy_authentication(&["NTLM".into()], "p", 1, true, "o:443", "CONNECT")
                .unwrap_err();
            match e {
                AuthError::Io(e) => assert_eq!(e.get_message(), message),
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn base64_decode_is_the_basic_decoder() {
        let ok = |s: &str| java_base64_decode(s).unwrap();
        assert_eq!(ok(""), b"");
        assert_eq!(ok("aGVsbG8K"), b"hello\n");
        // Padding may be left out; the unused low bits are not checked.
        assert_eq!(ok("aGk="), b"hi");
        assert_eq!(ok("aGk"), b"hi");
        assert_eq!(ok("aGl="), b"hi");
        assert_eq!(ok("YQ=="), b"a");
        assert_eq!(ok("YQ"), b"a");
    }

    /// The `IllegalArgumentException` messages of `Base64.Decoder.decode` (Base64.java:713,
    /// :842, :850, :872, :880); "%" is the recorded one (tests/data/proxy/http-407ntlm-bad).
    #[test]
    fn base64_decode_errors_are_the_jdks() {
        let err = |s: &str| java_base64_decode(s).unwrap_err();
        assert_eq!(err("%%%%"), "Illegal base64 character 25");
        assert_eq!(
            err("A"),
            "Input byte[] should at least have 2 bytes for base64 bytes"
        );
        // A byte above 0x7f is printed as a signed byte.
        assert_eq!(err("AA\u{e9}A"), "Illegal base64 character -17");
        // A char above U+00FF is `?` in ISO-8859-1.
        assert_eq!(err("AA\u{100}A"), "Illegal base64 character 3f");
        assert_eq!(err("=AAA"), "Input byte array has wrong 4-byte ending unit");
        assert_eq!(err("AA=A"), "Input byte array has wrong 4-byte ending unit");
        assert_eq!(err("AA="), "Input byte array has wrong 4-byte ending unit");
        assert_eq!(err("AAAAA"), "Last unit does not have enough valid bits");
        assert_eq!(err("A="), "Last unit does not have enough valid bits");
        assert_eq!(
            err("AA==AA"),
            "Input byte array has incorrect ending byte at 4"
        );
        assert_eq!(
            err("AAA=A"),
            "Input byte array has incorrect ending byte at 4"
        );
    }

    /// A type 2 that is not base64: the decoder's IllegalArgumentException.
    #[test]
    fn ntlm_type2_not_base64_is_illegal_argument() {
        let s = JvmNetState::new();
        s.install_proxy_authenticator("user", "pass");
        s.set_local_host_name("h");
        let a = s
            .get_http_proxy_authentication(&["NTLM".into()], "p", 1, false, "http://o/f", "GET")
            .unwrap()
            .unwrap();
        assert_eq!(
            s.ntlm_second_stage(&a, Some("NTLM %%%%")),
            Err(JavaUnchecked {
                class: JavaUnchecked::ILLEGAL_ARGUMENT,
                message: "Illegal base64 character 25".into(),
            })
        );
    }

    /// A 407 without `Proxy-Authenticate` in the second stage: the recorded NullPointerException.
    #[test]
    fn ntlm_second_stage_without_challenge_is_null_pointer() {
        let s = JvmNetState::new();
        s.install_proxy_authenticator("user", "pass");
        s.set_local_host_name("h");
        let a = s
            .get_http_proxy_authentication(&["NTLM".into()], "p", 1, false, "http://o/f", "GET")
            .unwrap()
            .unwrap();
        let e = s.ntlm_second_stage(&a, None).unwrap_err();
        assert_eq!(
            e.to_java_string(),
            "java.lang.NullPointerException: Cannot invoke \"String.length()\" because \
             \"<parameter3>\" is null"
        );
    }

    /// A Digest challenge without a nonce for an object that has one: the recorded
    /// NullPointerException.
    #[test]
    fn digest_nonce_dropped_is_null_pointer() {
        let mut p = DigestParameters::new();
        p.set_nonce(Some("n")).unwrap();
        assert_eq!(p.set_nonce(Some("n")), Ok(()));
        let e = p.set_nonce(None).unwrap_err();
        assert_eq!(
            e.to_java_string(),
            "java.lang.NullPointerException: Cannot invoke \"String.equals(Object)\" because \
             \"<parameter1>\" is null"
        );
        // Without a nonce yet, a missing one is taken.
        assert_eq!(DigestParameters::new().set_nonce(None), Ok(()));
    }
}
