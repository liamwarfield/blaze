//! The JDK state and proxy authentication that Bazel's downloader runs on.
//!
//! PORT: Bazel downloads with `java.net.HttpURLConnection` (`sun.net.www.protocol.http`), and
//! `ProxyHelper` configures it through JVM-wide state: the default `Authenticator` and the system
//! property `jdk.http.auth.tunneling.disabledSchemes`. Neither the JDK's classes nor its source
//! are part of Bazel's tree (the oracle's embedded JDK, Zulu 25.0.2, ships no `src.zip`), so this
//! module reproduces what the oracle does, as recorded with `scripts/proxy` (recordings in
//! `tests/data/proxy`, one directory per scenario, described in its `README.md`):
//!
//! - credentials are never sent before the proxy asks: a `CONNECT` or a request through the proxy
//!   gets `Proxy-authorization` only in answer to a 407, or from the authentication cache after an
//!   earlier answer to the same proxy succeeded;
//! - the scheme is chosen among the 407's `Proxy-Authenticate` challenges in the order Negotiate,
//!   Kerberos, Digest, NTLM, Basic; there is no fall back to Basic when the chosen scheme cannot
//!   answer;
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
//! the recordings of the oracle's 25.0.2). NTLM, which the JDK can answer, is not ported: it fails
//! with `unported!` at the point where the JDK would compute the answer. Negotiate/Kerberos
//! (GSS-API) is not applicable (see `select_challenge`): Blaze skips it as the oracle does without
//! Kerberos credentials.

use std::collections::{HashMap, HashSet};
use std::io::Read as _;
use std::sync::{Arc, Mutex, OnceLock};

use blaze_util::string_encoding::latin1_encode_lossy;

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
    /// and every request that uses it; `None` for Basic.
    digest: Option<Arc<DigestAuthentication>>,
}

/// The JDK's authentication cache holds the answer objects and removes them by identity: a
/// Digest answer is the same object whatever header it computed last.
impl PartialEq for AuthenticationInfo {
    fn eq(&self, other: &Self) -> bool {
        self.scheme == other.scheme
            && self.host == other.host
            && self.port == other.port
            && self.realm == other.realm
            && match (&self.digest, &other.digest) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => self.header_value == other.header_value,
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
    }
}

/// `AuthenticationHeader`: picks the challenge to answer among the response's
/// `Proxy-Authenticate` values, skipping disabled schemes. Order: Negotiate, Kerberos, Digest,
/// NTLM, Basic (recorded: NTLM is chosen over Basic, an unusable Digest over Basic, and nothing
/// falls back to Basic).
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
        // "If multiple entries exist for a particular scheme (unlikely) then the last one will be
        // used": `schemes.put` replaces an earlier challenge of the same scheme (recorded:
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
    /// The server proposed `qop=auth`.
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
    fn set_nonce(&mut self, s: Option<&str>) {
        // `if (nonce == null || !s.equals(nonce))`
        let changed = match (&self.nonce, s) {
            (None, _) => true,
            (Some(nonce), Some(s)) => s != nonce,
            (Some(_), None) => blaze_util::unported!(
                "DigestAuthentication.Parameters.setNonce",
                "a Digest challenge without a nonce after one with a nonce (the JDK throws \
                 NullPointerException)"
            ),
        };
        if changed {
            self.nonce = s.map(str::to_string);
            self.nc_count = 0;
            self.redo_cached_ha1 = true;
        }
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
        // MD5 and SHA-1 are disabled (`validateDigest` refuses them first) unless re-enabled,
        // which Blaze cannot do (no JVM options).
        "MD2" | "MD5" | "SHA-1" | "SHA3-224" | "SHA3-256" | "SHA3-384" | "SHA3-512"
        | "SHAKE128-256" | "SHAKE256-512" => {
            blaze_util::unported!(
                "MessageDigest.getInstance",
                "{name} for Digest authentication"
            )
        }
        _ => return None,
    };
    Some(f)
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
        self.params.lock().unwrap().set_nonce(Some(new_nonce));
        true
    }

    /// Takes the challenge's parameters and computes the answer for the request to
    /// `request_uri` with `method` (for a tunnel: `connectRequestURI` and `CONNECT`; through the
    /// proxy: `getRequestURI` and the request's method); `None` when the JDK sends no answer.
    // Java: sun/net/www/protocol/http/DigestAuthentication.java:375 DigestAuthentication.setHeaders (JDK 25.0.1)
    fn set_headers(
        &self,
        statics: &DigestStatics,
        p: &Challenge,
        request_uri: &str,
        method: &str,
    ) -> Option<String> {
        let mut params = self.params.lock().unwrap();
        params.set_nonce(p.find_value("nonce"));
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

        if !set_algorithm_names(p, &mut params) {
            return None;
        }

        if params.server_qop {
            params.set_new_cnonce();
        }

        self.get_header_value_impl(statics, &mut params, request_uri, method)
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
            // Put quotes around these String value parameters
            (
                format!(", algorithm=\"{algorithm}\""),
                ", qop=\"auth\"".to_string(),
            )
        } else {
            // Don't put quotes around them, per the RFC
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
            // RFC 2617 when qop=auth
            format!("{hash_a1}:{nonce_string}:{nc_value}:{cnonce}:auth:{hash_a2}")
        } else {
            // for compatibility with RFC 2069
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
        // The default, according to rfc2069
        None | Some("") => ("MD5".to_string(), "MD5".to_string()),
        Some(a) => {
            let a = a.to_uppercase();
            (a.clone(), a)
        }
    };
    if algorithm.ends_with("-SESS") {
        digest_name = algorithm[..algorithm.len() - 5].to_string();
        // suffix lower case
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
        // Normalizer.normalize(src, Normalizer.Form.NFC): ASCII is its own NFC.
        if !src.is_ascii() {
            blaze_util::unported!(
                "Normalizer.normalize",
                "NFC of a non-ASCII Digest string with charset=UTF-8"
            );
        }
        src.as_bytes().to_vec()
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

/// The JVM-wide state of one Bazel server: system properties set at run time, the default
/// `Authenticator`, the authentication cache, and `HttpURLConnection`'s statics.
#[derive(Debug, Default)]
pub struct JvmNetState {
    /// System properties set by Bazel at run time (none are set on the command line).
    system_properties: Mutex<HashMap<String, String>>,
    /// Initialised by the first `HttpURLConnection` (its class initialisation).
    http_url_connection_statics: OnceLock<HttpUrlConnectionStatics>,
    /// Initialised by the first Digest answer (`DigestAuthentication`'s class initialisation).
    digest_statics: OnceLock<DigestStatics>,
    /// `Authenticator.getDefault()` as ProxyHelper sets it: the proxy credentials.
    default_authenticator: Mutex<Option<PasswordAuthentication>>,
    /// `AuthCacheImpl`: proxy answers by (host, port, realm, scheme) and, for preemptive use, by
    /// (host, port).
    auth_cache: Mutex<AuthCache>,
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

    /// The state of this process (Bazel's server JVM).
    pub fn global() -> &'static JvmNetState {
        static GLOBAL: OnceLock<JvmNetState> = OnceLock::new();
        GLOBAL.get_or_init(JvmNetState::new)
    }

    /// `System.getProperties().putIfAbsent(key, value)`.
    pub fn put_property_if_absent(&self, key: &str, value: &str) {
        self.system_properties
            .lock()
            .unwrap()
            .entry(key.to_string())
            .or_insert_with(|| value.to_string());
    }

    /// `NetProperties.get`: the system property, else `conf/net.properties`.
    fn net_property(&self, key: &str) -> Option<String> {
        self.system_properties
            .lock()
            .unwrap()
            .get(key)
            .cloned()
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
            // add the default insecure algorithms to set
            process_prop_value(Some(DIGEST_DISABLED_ALGORITHMS), &mut algs, true);
            // remove any algorithms from disabled set that were opted-in by user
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
        // Basic and Digest both support preemptive authorization.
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

    /// `AuthenticationInfo.addToCache`.
    pub fn add_to_cache(&self, info: &AuthenticationInfo) {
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
        cache
            .by_server
            .insert((info.host.clone(), info.port), info.clone());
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
    ) -> Option<AuthenticationInfo> {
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
                // we can retry with the current credentials
                let digest = info.digest.as_ref().expect("only Digest goes stale");
                let value = digest
                    .get_header_value(self.digest_statics(), request_uri, method)
                    .unwrap_or_else(|| {
                        unreachable!(
                            "a Digest answer that was sent passed validateDigest and \
                             computeDigest"
                        )
                    });
                return Some(info.with_header_value(value));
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
    /// JDK has none (no usable challenge, no credentials, a Digest it cannot compute).
    pub fn get_http_proxy_authentication(
        &self,
        challenges: &[String],
        proxy_host: &str,
        proxy_port: i32,
        tunnel: bool,
        request_uri: &str,
        method: &str,
    ) -> Option<AuthenticationInfo> {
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
    ) -> Option<AuthenticationInfo> {
        let (scheme, challenge) = selected?;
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
            None => {
                self.new_proxy_authentication(scheme, &challenge, proxy_host, proxy_port, realm)?
            }
        };
        // `ret.setHeaders(this, p, raw)`; when it fails there is no answer.
        match &ret.digest {
            // BasicAuthentication.setHeaders: its fixed value, always true.
            None => Some(ret),
            Some(digest) => {
                let value =
                    digest.set_headers(self.digest_statics(), &challenge, request_uri, method)?;
                Some(ret.with_header_value(value))
            }
        }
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
    ) -> Option<AuthenticationInfo> {
        match scheme {
            AuthScheme::Basic => {
                let pw = self.request_password_authentication()?;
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
                })
            }
            AuthScheme::Digest => {
                let pw = self.request_password_authentication()?;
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
                })
            }
            AuthScheme::Ntlm => {
                self.request_password_authentication()?;
                blaze_util::unported!("NTLMAuthentication", "proxy challenge for NTLM")
            }
            AuthScheme::Negotiate | AuthScheme::Kerberos => {
                unreachable!("select_challenge does not return {scheme:?}")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
                p.set_nonce(c.find_value("nonce"));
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
                s.get_http_proxy_authentication(&[raw], "h", 1, true, "o:443", "CONNECT"),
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
            ),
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
        d.params.lock().unwrap().set_nonce(Some("old"));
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
}
