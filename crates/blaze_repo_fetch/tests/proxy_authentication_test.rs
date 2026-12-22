//! Proxy authentication against the oracle's recordings (`tests/data/proxy`, made with
//! `scripts/proxy/run oracle ...`; see the README there).
//!
//! Each test replays one scenario: a proxy on 127.0.0.1 answers the n-th request with the n-th
//! response of the scenario (the last repeats), exactly as `scripts/proxy/fake-proxy` did for
//! the oracle, and records every request head. The requests Blaze sends for a number of
//! connection objects (`HttpURLConnection`s: one per HttpConnector attempt) must equal the
//! oracle's first requests byte for byte, in order.
//!
//! A Digest answer carries a random cnonce, and so a response that differs per run: see
//! [`normalize_digest`]. An NTLM type 3 message carries a random client challenge and the time:
//! see [`normalize_ntlm`].
//!
//! Not compared: the TLS ClientHello inside a tunnel and its error text (rustls, not the JDK);
//! which connection a request goes on (the JDK reuses a keep-alive connection after a 200 through
//! the proxy, Blaze opens one per request; every request after a 407 is on a new connection in
//! both), except in the NTLM scenarios, where the message after a type 1 goes on the type 1's
//! connection and the connections are compared.

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use blaze_repo_fetch::downloader::http_connector::UrlConnection;
use blaze_repo_fetch::downloader::jdk_http_auth::{JvmNetState, digest_hex, ntlm_type3_recomputed};
use blaze_repo_fetch::downloader::proxy_helper::{ProxyInfo, create_proxy_info_in};
use blaze_repo_fetch::downloader::socket_transport::open_in;
use blaze_repo_fetch::errors::{IoException, IoExceptionKind};
use blaze_repo_fetch::uri::JavaUri;
use blaze_util::string_encoding::latin1_decode;

const SCHEMES: [(&str, &str); 17] = [
    ("basic", "Basic realm=\"blaze-proxy\""),
    (
        "basicutf8",
        "Basic realm=\"blaze-proxy\", charset=\"UTF-8\"",
    ),
    (
        "digest",
        "Digest realm=\"blaze-proxy\", nonce=\"0123456789abcdef\", qop=\"auth\", algorithm=MD5",
    ),
    (
        "digest256",
        "Digest realm=\"blaze-proxy\", nonce=\"0123456789abcdef\", qop=\"auth\", algorithm=SHA-256",
    ),
    (
        "digestnononce",
        "Digest realm=\"blaze-proxy\", qop=\"auth\", algorithm=SHA-256",
    ),
    (
        "digestutf8",
        "Digest realm=\"blaze-proxy\", nonce=\"0123456789abcdef\", qop=\"auth\", algorithm=SHA-256, charset=UTF-8",
    ),
    // `digest256` with the other algorithms of the JDK's provider (`digest-<ALG>`).
    (
        "digest-MD2",
        "Digest realm=\"blaze-proxy\", nonce=\"0123456789abcdef\", qop=\"auth\", algorithm=MD2",
    ),
    (
        "digest-SHA3-256",
        "Digest realm=\"blaze-proxy\", nonce=\"0123456789abcdef\", qop=\"auth\", algorithm=SHA3-256",
    ),
    (
        "digest-SHA3-512",
        "Digest realm=\"blaze-proxy\", nonce=\"0123456789abcdef\", qop=\"auth\", algorithm=SHA3-512",
    ),
    (
        "digest-SHAKE128-256",
        "Digest realm=\"blaze-proxy\", nonce=\"0123456789abcdef\", qop=\"auth\", algorithm=SHAKE128-256",
    ),
    (
        "digest-SHAKE256-512",
        "Digest realm=\"blaze-proxy\", nonce=\"0123456789abcdef\", qop=\"auth\", algorithm=SHAKE256-512",
    ),
    ("negotiate", "Negotiate"),
    ("ntlm", "NTLM"),
    // Not base64: '%' is outside the alphabet.
    ("ntlmbad", "NTLM %%%%"),
    // A CHALLENGE_MESSAGE (MS-NLMP §2.2.1.2) with Unicode and target information (`ntlm2`),
    // and one with OEM strings and none (`ntlm2oem`): challenge 0123456789abcdef, target BLAZE.
    (
        "ntlm2",
        "NTLM TlRMTVNTUAACAAAACgAKADAAAAAFgoEAASNFZ4mrze8AAAAAAAAAABIAEgA6AAAAQgBMAEEAWgBFAAIACgBCAEwAQQBaAEUAAAAAAA==",
    ),
    // `ntlm2` with the target information buffer at offset 0x7ffffffc: its end passes 2^31.
    (
        "ntlm2big",
        "NTLM TlRMTVNTUAACAAAACgAKADAAAAAFgoEAASNFZ4mrze8AAAAAAAAAABIAEgD8//9/QgBMAEEAWgBFAAIACgBCAEwAQQBaAEUAAAAAAA==",
    ),
    (
        "ntlm2oem",
        "NTLM TlRMTVNTUAACAAAABQAFADAAAAAGAgAAASNFZ4mrze8AAAAAAAAAAAAAAAA1AAAAQkxBWkU=",
    ),
];

fn data_dir(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/proxy")
        .join(name)
}

/// `scenario.txt`: `<url>[,<url>...] <VAR>=<proxy url with PORT> [<VAR>=<proxy url>...]
/// <responses>`; a `<url>` may be mirrors of one download, separated by `|`.
struct Scenario {
    /// Every URL in the order the downloads try them (mirrors flattened).
    urls: Vec<String>,
    /// The first variable's proxy URL (the one whose credentials a Digest answer uses).
    proxy_url: String,
    /// The proxy variables, in order.
    proxies: Vec<(String, String)>,
    responses: Vec<String>,
    /// The oracle's request heads, in order (`NN-cC.req`).
    oracle_requests: Vec<Vec<u8>>,
    /// The connection of each of them (the `C` of `NN-cC.req`).
    oracle_connections: Vec<usize>,
    /// The workstation name the recording's NTLM type 3 carries: `PROXY_RUN_HOSTNAME` of
    /// `run-environment.txt`, or for `PROXY_RUN_HOSTNAME_HEX` the name the oracle sent.
    hostname: Option<String>,
    /// The bytes of the recording machine's host name (either variable).
    hostname_bytes: Option<Vec<u8>>,
    /// `PROXY_RUN_HOSTS_NAME_HEX`: the names of the recording's hosts file besides localhost.
    hosts_names: Vec<Vec<u8>>,
}

fn scenario(name: &str) -> Scenario {
    let dir = data_dir(name);
    let text = std::fs::read(dir.join("scenario.txt")).unwrap();
    // The proxy URL holds UTF-8 bytes (the environment); keep them as an internal string.
    let text = latin1_decode(&text).into_owned();
    let fields: Vec<&str> = text.split_whitespace().collect();
    let mut reqs: Vec<(u32, PathBuf)> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "req"))
        .map(|p| {
            let n = p.file_name().unwrap().to_str().unwrap()
                [..p.file_name().unwrap().to_str().unwrap().find('-').unwrap()]
                .parse()
                .unwrap();
            (n, p)
        })
        .collect();
    reqs.sort();
    let environment = std::fs::read_to_string(dir.join("run-environment.txt")).unwrap_or_default();
    let plain = environment
        .lines()
        .find_map(|l| l.strip_prefix("PROXY_RUN_HOSTNAME="))
        .map(str::to_string);
    let unhex = |h: &str| -> Vec<u8> {
        (0..h.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap())
            .collect()
    };
    let hex = environment
        .lines()
        .find_map(|l| l.strip_prefix("PROXY_RUN_HOSTNAME_HEX="))
        .map(unhex);
    let hosts_names: Vec<Vec<u8>> = environment
        .lines()
        .find_map(|l| l.strip_prefix("PROXY_RUN_HOSTS_NAME_HEX="))
        .map(|list| list.split(',').map(unhex).collect())
        .unwrap_or_default();
    let oracle_requests: Vec<Vec<u8>> = reqs
        .iter()
        .map(|(_, p)| std::fs::read(p).unwrap())
        .collect();
    let hostname_bytes = hex
        .clone()
        .or_else(|| plain.as_ref().map(|p| p.as_bytes().to_vec()));
    let hostname = match hex {
        Some(_) => Some(oracle_workstation(&oracle_requests).expect("a type 3 in the recording")),
        None => plain,
    };
    let proxies: Vec<(String, String)> = fields[1..fields.len() - 1]
        .iter()
        .map(|f| {
            let (var, url) = f.split_once('=').unwrap();
            (var.to_string(), url.to_string())
        })
        .collect();
    Scenario {
        urls: fields[0]
            .split(',')
            .flat_map(|u| u.split('|'))
            .map(str::to_string)
            .collect(),
        proxy_url: proxies[0].1.clone(),
        proxies,
        responses: fields[fields.len() - 1]
            .split(',')
            .map(str::to_string)
            .collect(),
        oracle_connections: reqs
            .iter()
            .map(|(_, p)| {
                let name = p.file_name().unwrap().to_str().unwrap();
                let c = name.split('-').nth(1).unwrap();
                c.trim_start_matches('c')
                    .trim_end_matches(".req")
                    .parse()
                    .unwrap()
            })
            .collect(),
        oracle_requests,
        hostname,
        hostname_bytes,
        hosts_names,
    }
}

/// The workstation field (MS-NLMP §2.2.1.3, at offset 44) of the first NTLM type 3 message in
/// `requests`, which the recordings' type 2 asks for in UTF-16LE.
fn oracle_workstation(requests: &[Vec<u8>]) -> Option<String> {
    use base64::Engine as _;
    let b64 = base64::engine::general_purpose::STANDARD;
    requests.iter().find_map(|r| {
        let text = String::from_utf8_lossy(r).into_owned();
        let value = text.split("\r\n").find_map(|l| {
            l.to_ascii_lowercase()
                .starts_with("proxy-authorization: ntlm ")
                .then(|| l["Proxy-Authorization: NTLM ".len()..].to_string())
        })?;
        let msg = b64.decode(value).ok()?;
        if msg.get(8) != Some(&3) {
            return None;
        }
        let len = u16::from_le_bytes([msg[44], msg[45]]) as usize;
        let pos = u32::from_le_bytes(msg[48..52].try_into().unwrap()) as usize;
        let units: Vec<u16> = msg[pos..pos + len]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        Some(String::from_utf16(&units).unwrap())
    })
}

fn response(spec: &str, connect: bool) -> (Vec<u8>, bool) {
    if spec == "ok" {
        if connect {
            return (
                b"HTTP/1.1 200 Connection established\r\n\r\n".to_vec(),
                true,
            );
        }
        return (
            b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\nContent-Type: text/plain\r\n\r\nhello\n"
                .to_vec(),
            false,
        );
    }
    let (kind, schemes) = spec.split_once(':').unwrap();
    let mut out = String::from("HTTP/1.1 407 Proxy Authentication Required\r\n");
    // An empty list ("407:") sends no Proxy-Authenticate header.
    for s in schemes.split('+').filter(|s| !s.is_empty()) {
        let value = SCHEMES.iter().find(|(n, _)| *n == s).unwrap().1;
        out.push_str(&format!("Proxy-Authenticate: {value}\r\n"));
    }
    out.push_str("Content-Length: 0\r\n");
    if kind == "407close" {
        out.push_str("Connection: close\r\n\r\n");
    } else {
        out.push_str("Connection: keep-alive\r\nProxy-Connection: keep-alive\r\n\r\n");
    }
    (out.into_bytes(), false)
}

fn read_head(stream: &mut TcpStream) -> Option<Vec<u8>> {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        match stream.read(&mut byte) {
            Ok(1) => head.push(byte[0]),
            _ => return None,
        }
    }
    Some(head)
}

/// The request heads the scripted proxy received, and the connection (counted from 1 in order
/// of acceptance) each came on.
type Received = Arc<Mutex<(Vec<Vec<u8>>, Vec<usize>)>>;

/// The scripted proxy. Returns its port and what it receives.
fn fake_proxy(responses: Vec<String>) -> (u16, Received) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let requests: Received = Arc::new(Mutex::new((Vec::new(), Vec::new())));
    let recorded = requests.clone();
    std::thread::spawn(move || {
        for (accepted, socket) in listener.incoming().enumerate() {
            let Ok(mut client) = socket else { return };
            let recorded = recorded.clone();
            let responses = responses.clone();
            std::thread::spawn(move || {
                let _ = client.set_read_timeout(Some(Duration::from_secs(10)));
                while let Some(head) = read_head(&mut client) {
                    let n = {
                        let mut r = recorded.lock().unwrap();
                        r.0.push(head.clone());
                        r.1.push(accepted + 1);
                        r.0.len()
                    };
                    let spec = &responses[n.min(responses.len()) - 1];
                    let (bytes, tunnel) = response(spec, head.starts_with(b"CONNECT "));
                    if client.write_all(&bytes).is_err() {
                        return;
                    }
                    if tunnel {
                        // Read the ClientHello, then end the tunnel.
                        let mut buf = [0u8; 4096];
                        let _ = client.read(&mut buf);
                        let _ = client.shutdown(Shutdown::Both);
                        return;
                    }
                }
            });
        }
    });
    (port, requests)
}

/// What one connection object gave.
#[derive(Debug)]
enum Outcome {
    Response(i32, Vec<u8>),
    Error(String),
    /// An `UnknownHostException` (its message), which HttpConnector reports as "Unknown host: "
    /// followed by the message and does not retry.
    UnknownHost(String),
    /// An `IllegalArgumentException` (its message), which HttpConnector reports as an
    /// UnrecoverableHttpException with that message.
    IllegalArgument(String),
    /// A Java unchecked exception nothing catches (the server crashes): the panic's text,
    /// `Throwable.toString()` of the exception. Nothing is opened after it.
    Crash(String),
}

fn read_body(mut c: UrlConnection) -> Result<Vec<u8>, IoException> {
    let mut stream = c.get_input_stream()?;
    let mut out = Vec::new();
    let mut buf = [0u8; 64];
    loop {
        let n = stream.read(&mut buf)?;
        if n == 0 {
            return Ok(out);
        }
        out.extend_from_slice(&buf[..n]);
    }
}

/// The user and password of the scenario's proxy URL (`http://user:pass@...`), as written.
fn proxy_credentials(proxy_url: &str) -> Option<(String, String)> {
    let rest = proxy_url.split_once("://")?.1;
    let (userinfo, _) = rest.split_once('@')?;
    let (user, pass) = userinfo.split_once(':')?;
    Some((user.to_string(), pass.to_string()))
}

fn sha256_hex(s: &str) -> String {
    use sha2::Digest as _;
    sha2::Sha256::digest(s.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The `key=value` / `key="value"` fields of a Digest header value (after `Digest `).
fn digest_fields(v: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = v;
    while !rest.is_empty() {
        let (key, after) = rest.split_once('=').unwrap();
        let (value, after) = if let Some(quoted) = after.strip_prefix('"') {
            let end = quoted.find('"').unwrap();
            (&quoted[..end], &quoted[end + 1..])
        } else {
            match after.find(',') {
                Some(i) => (&after[..i], &after[i..]),
                None => (after, ""),
            }
        };
        out.push((key.trim().to_string(), value.to_string()));
        rest = after.trim_start_matches([',', ' ']);
    }
    out
}

/// Request heads as text, with each Digest answer made comparable: its `response` is checked
/// against its own cnonce (RFC 7616 with `qop=auth` and SHA-256, the only Digest the recordings
/// answer; the same check runs on the oracle's requests, which shows the formula is the JDK's),
/// then replaced by a mark, and its `cnonce` is replaced by its number in order of first use in
/// the run, which keeps visible which requests share a cnonce.
/// `utf8`: the challenge says charset=UTF-8 (`digestutf8`), so the JDK hashes the NFC form of
/// `user:realm:` (DigestAuthentication.encode).
fn normalize_digest(
    requests: &[Vec<u8>],
    credentials: Option<&(String, String)>,
    utf8: bool,
) -> Vec<String> {
    let mut cnonces: Vec<String> = Vec::new();
    requests
        .iter()
        .map(|r| {
            let text = String::from_utf8_lossy(r).into_owned();
            let method = text.split(' ').next().unwrap().to_string();
            let mut out = String::new();
            for line in text.split_inclusive("\r\n") {
                let lower = line.to_ascii_lowercase();
                if !lower.starts_with("proxy-authorization: digest ") {
                    out.push_str(line);
                    continue;
                }
                let (name, value) = line.split_once(": ").unwrap();
                let value = value.trim_end_matches("\r\n");
                let fields = digest_fields(&value["Digest ".len()..]);
                let get = |k: &str| {
                    fields
                        .iter()
                        .find(|(f, _)| f == k)
                        .map(|(_, v)| v.as_str())
                        .unwrap_or_else(|| panic!("no {k} in {value}"))
                };
                // SHA-256 is computed here on its own; the other algorithms with the crate's
                // functions, which the oracle's recorded answers check (each test checks its
                // recording's answers too). The algorithm field is compared with the oracle's.
                let hex = |s: &str| match get("algorithm") {
                    "SHA-256" => sha256_hex(s),
                    alg @ ("MD2" | "SHA3-256" | "SHA3-512" | "SHAKE128-256" | "SHAKE256-512") => {
                        digest_hex(alg, s.as_bytes()).unwrap()
                    }
                    alg => panic!("algorithm {alg} in {value}"),
                };
                assert_eq!(get("qop"), "auth", "{value}");
                let (user, pass) = credentials.expect("a Digest scenario has credentials");
                // The proxy URL's user info is percent-decoded as UTF-8 (ProxyHelper).
                let user = utf8_percent_decode(user);
                // The header is written in ISO-8859-1: `?` for a char above U+00FF (the check
                // reads the head as UTF-8, so it has no user with a char from U+0080 to U+00FF).
                let header_user: String = user
                    .chars()
                    .map(|c| {
                        assert!(!('\u{80}'..='\u{ff}').contains(&c), "{user:?}");
                        if c > '\u{ff}' { '?' } else { c }
                    })
                    .collect();
                assert_eq!(get("username"), header_user);
                let a1 = format!("{user}:{}:", get("realm"));
                let a1: String = if utf8 {
                    use unicode_normalization::UnicodeNormalization as _;
                    a1.nfc().collect()
                } else {
                    assert!(a1.is_ascii(), "{a1:?}");
                    a1
                };
                let ha1 = hex(&format!("{a1}{pass}"));
                let ha2 = hex(&format!("{method}:{}", get("uri")));
                let expected = hex(&format!(
                    "{ha1}:{}:{}:{}:auth:{ha2}",
                    get("nonce"),
                    get("nc"),
                    get("cnonce")
                ));
                assert_eq!(get("response"), expected, "{value}");
                let cnonce = get("cnonce").to_string();
                let n = match cnonces.iter().position(|c| *c == cnonce) {
                    Some(i) => i + 1,
                    None => {
                        cnonces.push(cnonce.clone());
                        cnonces.len()
                    }
                };
                let value = value
                    .replace(
                        &format!("response=\"{}\"", get("response")),
                        "response=\"<checked>\"",
                    )
                    .replace(
                        &format!("cnonce=\"{cnonce}\""),
                        &format!("cnonce=\"<cnonce {n}>\""),
                    );
                out.push_str(&format!("{name}: {value}\r\n"));
            }
            out
        })
        .collect()
}

/// The NTLM type 2 message the scenario's proxy sends (its `ntlm2` or `ntlm2oem` response).
fn scenario_type2(responses: &[String]) -> Option<Vec<u8>> {
    use base64::Engine as _;
    responses.iter().find_map(|spec| {
        let (_, schemes) = spec.split_once(':')?;
        schemes
            .split('+')
            .find(|s| s.starts_with("ntlm2"))
            .map(|s| {
                let value = SCHEMES.iter().find(|(n, _)| *n == s).unwrap().1;
                base64::engine::general_purpose::STANDARD
                    .decode(&value["NTLM ".len()..])
                    .unwrap()
            })
    })
}

/// `%XX` escapes of a URL's user info decoded (ASCII only, as the scenarios use them).
/// `%XX` escapes as UTF-8 bytes (the rest kept).
fn utf8_percent_decode(s: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = s.as_bytes();
    while let Some(i) = rest.iter().position(|&b| b == b'%') {
        bytes.extend_from_slice(&rest[..i]);
        bytes.push(
            u8::from_str_radix(std::str::from_utf8(&rest[i + 1..i + 3]).unwrap(), 16).unwrap(),
        );
        rest = &rest[i + 3..];
    }
    bytes.extend_from_slice(rest);
    String::from_utf8(bytes).unwrap()
}

fn percent_decode(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        out.push(u8::from_str_radix(&rest[i + 1..i + 3], 16).unwrap() as char);
        rest = &rest[i + 3..];
    }
    out.push_str(rest);
    out
}

/// Request heads (from [`normalize_digest`]) with each NTLM type 3 message made comparable.
///
/// The message is first checked: its domain, user and host fields must be the scenario's
/// (`DOMAIN\user` of the proxy URL, the recording's host name), and its LMv2 and NTLMv2
/// responses must be the ones the password gives for the client challenge and the time the
/// message carries ([`ntlm_type3_recomputed`]; the same check runs on the oracle's requests).
/// Then these bytes, which differ per run, are set to zero:
/// - the whole LMv2 response (MS-NLMP §2.2.2.4 LMv2_RESPONSE): 16 bytes of HMAC-MD5 over the
///   client challenge, then the client challenge (8 random bytes);
/// - in the NTLMv2 response (§2.2.2.8 NTLMv2_RESPONSE), the 16-byte NTProofStr (an HMAC-MD5
///   over the timestamp and the client challenge) and, in its NTLMv2_CLIENT_CHALLENGE
///   (§2.2.2.7), TimeStamp (bytes 8 to 15, the time of the answer) and ChallengeFromClient
///   (bytes 16 to 23, the same random bytes as in LMv2).
///
/// Everything else (layout, flags, fields, the blob's version bytes and the target
/// information) is compared as sent.
fn normalize_ntlm(
    requests: Vec<String>,
    credentials: Option<&(String, String)>,
    type2: Option<&[u8]>,
    hostname: Option<&str>,
) -> Vec<String> {
    use base64::Engine as _;
    let b64 = base64::engine::general_purpose::STANDARD;
    requests
        .into_iter()
        .map(|text| {
            let mut out = String::new();
            for line in text.split_inclusive("\r\n") {
                let lower = line.to_ascii_lowercase();
                if !lower.starts_with("proxy-authorization: ntlm ") {
                    out.push_str(line);
                    continue;
                }
                let (name, value) = line.split_once(": ").unwrap();
                let value = value.trim_end_matches("\r\n");
                let mut msg = b64.decode(&value["NTLM ".len()..]).unwrap();
                if msg[8] != 3 {
                    out.push_str(line);
                    continue;
                }
                let type2 = type2.expect("a type 3 message answers the scenario's type 2");
                let (user, pass) = credentials.expect("an NTLM scenario has credentials");
                let user = percent_decode(user);
                let (domain, user) = match user.split_once('\\') {
                    Some((d, u)) => (d.to_uppercase(), u.to_string()),
                    None => (String::new(), user),
                };
                let field = |offset: usize| -> String {
                    let len = u16::from_le_bytes([msg[offset], msg[offset + 1]]) as usize;
                    let pos = u32::from_le_bytes(msg[offset + 4..offset + 8].try_into().unwrap())
                        as usize;
                    let b = &msg[pos..pos + len];
                    if msg[60] & 1 == 1 {
                        let units: Vec<u16> = b
                            .chunks_exact(2)
                            .map(|c| u16::from_le_bytes([c[0], c[1]]))
                            .collect();
                        String::from_utf16(&units).unwrap()
                    } else {
                        latin1_decode(b).into_owned()
                    }
                };
                assert_eq!(field(28), domain, "{value}");
                assert_eq!(field(36), user, "{value}");
                assert_eq!(
                    Some(field(44).as_str()),
                    hostname,
                    "the recording's host name"
                );
                assert_eq!(
                    ntlm_type3_recomputed(&msg, type2, pass).as_deref(),
                    Some(msg.as_slice()),
                    "{value}"
                );
                let buffer = |msg: &[u8], offset: usize| {
                    let len = u16::from_le_bytes([msg[offset], msg[offset + 1]]) as usize;
                    let pos = u32::from_le_bytes(msg[offset + 4..offset + 8].try_into().unwrap())
                        as usize;
                    (pos, len)
                };
                let (lm_pos, lm_len) = buffer(&msg, 12);
                msg[lm_pos..lm_pos + lm_len].fill(0);
                let (nt_pos, nt_len) = buffer(&msg, 20);
                if nt_len > 0 {
                    msg[nt_pos..nt_pos + 16].fill(0);
                    msg[nt_pos + 16 + 8..nt_pos + 16 + 24].fill(0);
                }
                out.push_str(&format!("{name}: NTLM <masked> {}\r\n", b64.encode(&msg)));
            }
            out
        })
        .collect()
}

/// The proxy URL `ProxyHelper.createProxyIfNeeded` takes for `url`: `https_proxy`, else
/// `HTTPS_PROXY` for https; `http_proxy`, else `HTTP_PROXY` for http.
fn proxy_for<'a>(proxies: &'a [(String, String)], url: &JavaUri) -> Option<&'a str> {
    let names: [&str; 2] = match url.get_scheme() {
        Some("https") => ["https_proxy", "HTTPS_PROXY"],
        _ => ["http_proxy", "HTTP_PROXY"],
    };
    names
        .iter()
        .find_map(|n| proxies.iter().find(|(v, _)| v == n))
        .map(|(_, u)| u.as_str())
}

/// Runs `opens` connection objects for each URL of the scenario (in a fresh JVM state, after a
/// direct connection first when `direct_first`), and checks the requests against the oracle.
fn run(name: &str, opens: usize, direct_first: bool, expected_requests: usize) -> Vec<Outcome> {
    let urls = scenario(name).urls.len();
    run_opens(name, &vec![opens; urls], direct_first, expected_requests)
}

/// [`run`] with `opens[i]` connection objects for the i-th URL (mirrors flattened: a download
/// that falls back to its next mirror after HttpConnector's attempts at the first).
fn run_opens(
    name: &str,
    opens: &[usize],
    direct_first: bool,
    expected_requests: usize,
) -> Vec<Outcome> {
    let s = scenario(name);
    assert_eq!(opens.len(), s.urls.len());
    let (port, requests) = fake_proxy(s.responses.clone());
    let state = JvmNetState::new();
    if let Some(hostname) = &s.hostname_bytes {
        // The recording was made on a machine of that name (`scripts/proxy/run`,
        // PROXY_RUN_HOSTNAME or PROXY_RUN_HOSTNAME_HEX), which its resolver knew; NTLM sends
        // it, or "localhost".
        state.set_local_host_name_bytes(hostname);
    }
    for name in &s.hosts_names {
        state.add_resolvable_host_name_bytes(name);
    }
    if direct_first {
        // A download without a proxy made the first HttpURLConnection.
        state.http_url_connection_class_init();
    }
    let outcomes = open_all(&state, &s, port, opens);
    let (got, connections) = requests.lock().unwrap().clone();
    let credentials = proxy_credentials(&s.proxy_url);
    let type2 = scenario_type2(&s.responses);
    let show = |r: &[Vec<u8>]| -> Vec<String> {
        normalize_ntlm(
            normalize_digest(
                r,
                credentials.as_ref(),
                s.responses.iter().any(|r| r.contains("digestutf8")),
            ),
            credentials.as_ref(),
            type2.as_deref(),
            s.hostname.as_deref(),
        )
    };
    assert_eq!(got.len(), expected_requests, "{:#?}", show(&got));
    assert!(s.oracle_requests.len() >= got.len());
    assert_eq!(show(&got), show(&s.oracle_requests[..got.len()]));
    if s.responses.iter().any(|r| r.contains("ntlm")) {
        assert_eq!(
            connections,
            s.oracle_connections[..got.len()],
            "the connection of each request"
        );
    }
    outcomes
}

/// `opens[i]` connection objects for the i-th URL of `s`, each through the scenario's proxy for
/// that URL (its `PORT` replaced by `port`), as HttpConnector makes them.
fn open_all(state: &JvmNetState, s: &Scenario, port: u16, opens: &[usize]) -> Vec<Outcome> {
    let mut outcomes = Vec::new();
    for (url, &opens) in s.urls.iter().zip(opens) {
        let url = JavaUri::create(url).unwrap();
        let proxy_url = proxy_for(&s.proxies, &url).map(|u| u.replace("PORT", &port.to_string()));
        for _ in 0..opens {
            // What HttpConnector does per attempt: ProxyHelper, then the request properties.
            let proxy: ProxyInfo =
                create_proxy_info_in(state, proxy_url.as_deref(), None, None).unwrap();
            let mut headers = Vec::new();
            if proxy.has_credentials() && url.get_scheme() == Some("http") {
                headers.push((
                    "Proxy-Authorization".to_string(),
                    proxy.get_proxy_authorization_header().unwrap(),
                ));
            }
            headers.push(("Accept-Encoding".to_string(), "gzip".to_string()));
            headers.push(("User-Agent".to_string(), "Bazel/release 9.3.2".to_string()));
            // A path that is not ported panics (`unported!`) and fails the test with its message;
            // a panic that stands for a Java unchecked exception (its text starts with the
            // class, `java.`) is the crash.
            let opened = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                open_in(state, &url, &proxy, &headers, 5000, 5000)
            }));
            let opened = match opened {
                Ok(opened) => opened,
                Err(p) => {
                    let text = p
                        .downcast_ref::<String>()
                        .cloned()
                        .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                        .unwrap_or_default();
                    if !text.starts_with("java.") {
                        std::panic::resume_unwind(p);
                    }
                    outcomes.push(Outcome::Crash(text));
                    return outcomes;
                }
            };
            outcomes.push(match opened {
                Ok(c) => {
                    let code = c.get_response_code();
                    Outcome::Response(code, read_body(c).unwrap())
                }
                Err(e) if e.kind == IoExceptionKind::UnknownHostException => {
                    Outcome::UnknownHost(e.get_message().to_string())
                }
                Err(e) if e.kind == IoExceptionKind::IllegalArgumentException => {
                    Outcome::IllegalArgument(e.get_message().to_string())
                }
                Err(e) => Outcome::Error(e.get_message().to_string()),
            });
        }
    }
    outcomes
}

const TUNNEL_407: &str =
    "Unable to tunnel through proxy. Proxy returns \"HTTP/1.1 407 Proxy Authentication Required\"";

fn assert_tunnel_failed(o: &Outcome) {
    match o {
        Outcome::Error(m) => assert_eq!(m, TUNNEL_407),
        other => panic!("{other:?}"),
    }
}

fn assert_tls_after_tunnel(o: &Outcome) {
    match o {
        Outcome::Error(m) => assert_ne!(m, TUNNEL_407),
        other => panic!("{other:?}"),
    }
}

fn assert_response(o: &Outcome, code: i32) {
    match o {
        Outcome::Response(c, body) => {
            assert_eq!(*c, code);
            if code == 200 {
                assert_eq!(body, b"hello\n");
            }
        }
        other => panic!("{other:?}"),
    }
}

// --- https through the proxy (CONNECT) -----------------------------------------------------

/// No challenge: the CONNECT carries no credentials (Blaze sent them before the fix).
#[test]
fn https_200_creds() {
    let o = run("https-200-creds", 2, false, 2);
    assert_tls_after_tunnel(&o[0]);
    assert_tls_after_tunnel(&o[1]);
}

/// Basic challenge: answered on a new connection, then cached and sent up front.
#[test]
fn https_407basic_ok() {
    let o = run("https-407basic-ok", 2, false, 3);
    assert_tls_after_tunnel(&o[0]);
    assert_tls_after_tunnel(&o[1]);
}

#[test]
fn https_407basic_close() {
    let o = run("https-407basic-close", 2, false, 3);
    assert_tls_after_tunnel(&o[0]);
}

/// Wrong password: 20 requests, then the tunnel fails; nothing was cached.
#[test]
fn https_407basic_wrong() {
    let o = run("https-407basic-wrong", 2, false, 40);
    assert_tunnel_failed(&o[0]);
}

#[test]
fn https_407basic_nocreds() {
    let o = run("https-407basic-nocreds", 2, false, 2);
    assert_tunnel_failed(&o[0]);
    assert_tunnel_failed(&o[1]);
}

/// An HttpURLConnection made before ProxyHelper saw credentials: Basic stays disabled for
/// tunnels (the oracle's recording: a direct registry fetch came first).
#[test]
fn https_407basic_after_direct() {
    let o = run("https-407basic-after-direct", 2, true, 2);
    assert_tunnel_failed(&o[0]);
    assert_tunnel_failed(&o[1]);
}

/// Cached credentials refused: they leave the cache, the Authenticator's go out until the
/// limit, and the next connection object starts without credentials.
#[test]
fn https_cache_evict() {
    let o = run("https-cache-evict", 3, false, 42);
    assert_tls_after_tunnel(&o[0]);
    assert_tunnel_failed(&o[1]);
    assert_tunnel_failed(&o[2]);
}

#[test]
fn https_enc_raw() {
    let o = run("https-enc-raw", 1, false, 2);
    assert_tls_after_tunnel(&o[0]);
}

#[test]
fn https_enc_pct() {
    let o = run("https-enc-pct", 1, false, 2);
    assert_tls_after_tunnel(&o[0]);
}

#[test]
fn https_enc_raw_utf8() {
    let o = run("https-enc-raw-utf8", 1, false, 2);
    assert_tls_after_tunnel(&o[0]);
}

/// Two Basic challenges: the later one (`charset="UTF-8"`) is answered, in UTF-8.
#[test]
fn https_407basic_dup() {
    let o = run("https-407basic-dup", 2, false, 3);
    assert_tls_after_tunnel(&o[0]);
    assert_tls_after_tunnel(&o[1]);
}

/// Two Basic challenges, the UTF-8 one first: the later one (no charset) is answered, in
/// ISO-8859-1.
#[test]
fn https_407basic_dup_rev() {
    let o = run("https-407basic-dup-rev", 2, false, 3);
    assert_tls_after_tunnel(&o[0]);
    assert_tls_after_tunnel(&o[1]);
}

/// Two Digest challenges, SHA-256 first: the later one (MD5) is chosen and gives no answer.
#[test]
fn https_407digest_dup() {
    let o = run("https-407digest-dup", 3, false, 3);
    assert_tunnel_failed(&o[0]);
    assert_tunnel_failed(&o[1]);
    assert_tunnel_failed(&o[2]);
}

/// Two Digest challenges, MD5 first: the later one (SHA-256) is answered, 20 requests per
/// connection object as in https-407digest256.
#[test]
fn https_407digest_dup_rev() {
    let o = run("https-407digest-dup-rev", 2, false, 40);
    assert_tunnel_failed(&o[0]);
    assert_tunnel_failed(&o[1]);
}

/// An https download through `HTTPS_PROXY=http://user:pass@...` answers the proxy's 407 with
/// Basic, which the JDK caches for the proxy; after its 8 attempts fail at TLS, the download
/// falls back to its http mirror through `HTTP_PROXY=http://...` (the same proxy, no
/// credentials, so no caller `Proxy-Authorization`): the cached answer goes first, appended right
/// after the caller's headers.
#[test]
fn mirror_407basic_cached() {
    let o = run_opens("mirror-407basic-cached", &[8, 1], false, 10);
    for x in &o[..8] {
        assert_tls_after_tunnel(x);
    }
    assert_response(&o[8], 200);
}

/// As [`mirror_407basic_cached`] with no 407 to the tunnels: the http mirror's request gets the
/// 407, the `Authenticator` (installed for `HTTPS_PROXY`'s credentials) answers, and the header
/// goes last, after `Proxy-Connection`.
#[test]
fn mirror_407basic_authenticator() {
    let o = run_opens("mirror-407basic-authenticator", &[8, 1], false, 10);
    for x in &o[..8] {
        assert_tls_after_tunnel(x);
    }
    assert_response(&o[8], 200);
}

/// As [`mirror_407basic_cached`] with the cached answer refused once: it leaves the cache, the
/// new answer keeps the place the cached one took.
#[test]
fn mirror_407basic_cached_refused() {
    let o = run_opens("mirror-407basic-cached-refused", &[8, 1], false, 11);
    for x in &o[..8] {
        assert_tls_after_tunnel(x);
    }
    assert_response(&o[8], 200);
}

/// The CONNECT `Host` has the port when it is not 443.
#[test]
fn https_port() {
    let o = run("https-port", 1, false, 2);
    assert_tls_after_tunnel(&o[0]);
}

/// The oracle sends nothing for Digest with MD5 (disabled in the JDK,
/// `http.auth.digest.disabledAlgorithms`): one CONNECT per connection object, then the tunnel
/// fails.
#[test]
fn https_407digest() {
    let o = run("https-407digest", 3, false, 3);
    assert_tunnel_failed(&o[0]);
    assert_tunnel_failed(&o[1]);
    assert_tunnel_failed(&o[2]);
}

/// Digest SHA-256, refused every time: 20 requests per connection object (the first without
/// credentials, then a new answer each time: nc=00000001 and a new cnonce), then the tunnel
/// fails.
#[test]
fn https_407digest256() {
    let o = run("https-407digest256", 2, false, 40);
    assert_tunnel_failed(&o[0]);
    assert_tunnel_failed(&o[1]);
}

/// Digest SHA-256 accepted: the answer is cached and every later CONNECT sends it first, with the
/// count going up and a new cnonce after five uses.
#[test]
fn https_407digest256_ok() {
    let o = run("https-407digest256-ok", 8, false, 9);
    for outcome in &o {
        assert_tls_after_tunnel(outcome);
    }
}

#[test]
fn https_407digest256_nocreds() {
    let o = run("https-407digest256-nocreds", 2, false, 2);
    assert_tunnel_failed(&o[0]);
    assert_tunnel_failed(&o[1]);
}

/// The proxy answers every message with a bare NTLM challenge: a type 1 on a new connection,
/// the same type 1 again on that connection (the bare challenge answers the second stage with
/// a type 1 too), then a new connection; 39 requests, then the tunnel fails.
#[test]
fn https_407ntlm() {
    let o = run("https-407ntlm", 1, false, 39);
    assert_tunnel_failed(&o[0]);
}

/// Type 1, the proxy's type 2 (Unicode, with target information), type 3 on the same
/// connection, tunnel. The next attempt sends no credentials first (NTLM is never sent before
/// the proxy asks).
#[test]
fn https_407ntlm2_ok() {
    let o = run("https-407ntlm2-ok", 2, false, 4);
    assert_tls_after_tunnel(&o[0]);
    assert_tls_after_tunnel(&o[1]);
}

/// The type 3 is refused with a bare NTLM challenge: a new type 1 on a new connection, and so
/// on, 39 requests, then the tunnel fails.
#[test]
fn https_407ntlm2_refused() {
    let o = run("https-407ntlm2-refused", 1, false, 39);
    assert_tunnel_failed(&o[0]);
}

#[test]
fn https_407ntlm_nocreds() {
    let o = run("https-407ntlm-nocreds", 2, false, 2);
    assert_tunnel_failed(&o[0]);
    assert_tunnel_failed(&o[1]);
}

/// NTLM is preferred to Basic: a type 1, not Basic; the proxy lets the tunnel through.
#[test]
fn https_407ntlm_basic() {
    let o = run("https-407ntlm-basic", 2, false, 3);
    assert_tls_after_tunnel(&o[0]);
    assert_tls_after_tunnel(&o[1]);
}

/// Digest (MD5) is preferred to Basic; the oracle then sends nothing at all. The proxy answers
/// 200 from its second CONNECT on, so the later attempts get through the tunnel (and fail at TLS).
#[test]
fn https_407digestmd5_basic() {
    let o = run("https-407digestmd5-basic", 3, false, 3);
    assert_tunnel_failed(&o[0]);
    assert_tls_after_tunnel(&o[1]);
    assert_tls_after_tunnel(&o[2]);
}

/// The oracle has no Kerberos credentials: Negotiate is skipped, nothing else is offered, the
/// CONNECT goes out without credentials once per connection object and the tunnel fails.
#[test]
fn https_407negotiate() {
    let o = run("https-407negotiate", 3, false, 3);
    assert_tunnel_failed(&o[0]);
    assert_tunnel_failed(&o[1]);
    assert_tunnel_failed(&o[2]);
}

/// Negotiate is skipped (no Kerberos credentials); Digest (MD5) is chosen next and cannot answer;
/// nothing falls back to NTLM or Basic.
#[test]
fn https_407multi() {
    let o = run("https-407multi", 3, false, 3);
    assert_tunnel_failed(&o[0]);
    assert_tunnel_failed(&o[1]);
    assert_tunnel_failed(&o[2]);
}

// --- http through the proxy ------------------------------------------------------------------

/// Bazel's own `Proxy-Authorization` (HttpConnector, internal bytes) goes with the first request.
#[test]
fn http_200_creds() {
    let o = run("http-200-creds", 1, false, 1);
    assert_response(&o[0], 200);
}

#[test]
fn http_200_nocreds() {
    let o = run("http-200-nocreds", 1, false, 1);
    assert_response(&o[0], 200);
}

#[test]
fn http_407basic_ok() {
    let o = run("http-407basic-ok", 1, false, 2);
    assert_response(&o[0], 200);
}

/// 20 requests, then the 407 is the response (HttpConnector: "GET returned 407 ...").
#[test]
fn http_407basic_wrong() {
    let o = run("http-407basic-wrong", 1, false, 20);
    assert_response(&o[0], 407);
}

#[test]
fn http_407basic_nocreds() {
    let o = run("http-407basic-nocreds", 1, false, 1);
    assert_response(&o[0], 407);
}

/// Digest MD5 (disabled): Bazel's Basic only, and the 407 is the response.
#[test]
fn http_407digest() {
    let o = run("http-407digest", 1, false, 1);
    assert_response(&o[0], 407);
}

/// Digest SHA-256: the JDK's answer replaces the value of Bazel's `Proxy-Authorization` in place.
#[test]
fn http_407digest256() {
    let o = run("http-407digest256", 1, false, 2);
    assert_response(&o[0], 200);
}

/// The second download sends the cached Digest answer first, for its own URI, with nc=00000002
/// and the same cnonce.
#[test]
fn http_407digest256_twice() {
    let o = run("http-407digest256-twice", 1, false, 3);
    assert_response(&o[0], 200);
    assert_response(&o[1], 200);
}

/// Digest with `algorithm=SHA3-256`: the JDK's provider has it and does not disable it, so the
/// answer is computed with SHA3-256.
#[test]
fn http_407digest_sha3_256() {
    let o = run("http-407digest-sha3-256", 1, false, 2);
    assert_response(&o[0], 200);
}

/// The same with `algorithm=SHA3-512`.
#[test]
fn http_407digest_sha3_512() {
    let o = run("http-407digest-sha3-512", 1, false, 2);
    assert_response(&o[0], 200);
}

/// The same with `algorithm=SHAKE128-256` (256 bits out).
#[test]
fn http_407digest_shake128() {
    let o = run("http-407digest-shake128", 1, false, 2);
    assert_response(&o[0], 200);
}

/// The same with `algorithm=SHAKE256-512` (512 bits out).
#[test]
fn http_407digest_shake256() {
    let o = run("http-407digest-shake256", 1, false, 2);
    assert_response(&o[0], 200);
}

/// The same with `algorithm=MD2`: the disabled list has only MD5 and SHA-1.
#[test]
fn http_407digest_md2() {
    let o = run("http-407digest-md2", 1, false, 2);
    assert_response(&o[0], 200);
}

/// Digest SHA-256 with charset=UTF-8 and the user `e\u{301}user` (`e%CC%81user` in the proxy
/// URL): the JDK hashes the NFC form (`\u{e9}user`); the header's `username` is `e?user`.
#[test]
fn http_407digestutf8_decomposed() {
    let o = run("http-407digestutf8-decomposed", 1, false, 2);
    assert_response(&o[0], 200);
}

/// The same with `a\u{301}\u{323}user`: NFC puts the dot below first and composes it
/// (`\u{1ea1}\u{301}user`).
#[test]
fn http_407digestutf8_reorder() {
    let o = run("http-407digestutf8-reorder", 1, false, 2);
    assert_response(&o[0], 200);
}

/// Through the proxy without a tunnel the JDK's NTLM header replaces the value of Bazel's
/// `Proxy-Authorization` (Basic) in place. A bare challenge every time: 39 requests, then the
/// 407 is the response.
#[test]
fn http_407ntlm() {
    let o = run("http-407ntlm", 1, false, 39);
    assert_response(&o[0], 407);
}

#[test]
fn http_407ntlm2_ok() {
    let o = run("http-407ntlm2-ok", 1, false, 3);
    assert_response(&o[0], 200);
}

/// The proxy's type 2 asks for OEM strings: the type 3 carries them in ISO-8859-1, and its
/// NTLMv2 blob has no target information.
#[test]
fn http_407ntlm2oem_ok() {
    let o = run("http-407ntlm2oem-ok", 1, false, 3);
    assert_response(&o[0], 200);
}

/// The machine's host name is `h\xe9st` (0xE9 alone, not UTF-8; `PROXY_RUN_HOSTNAME_HEX`): the
/// JDK makes it "hést", which the lookup finds under the same bytes, and the type 3 carries it.
#[test]
fn http_407ntlm2_host_latin1() {
    let o = run("http-407ntlm2-host-latin1", 1, false, 3);
    assert_response(&o[0], 200);
}

/// The host name holds the UTF-8 bytes of "é": the name is "hést" again, but its lookup bytes
/// (0xE9) are not the machine's name, so the type 3 carries "localhost".
#[test]
fn http_407ntlm2_host_utf8() {
    let o = run("http-407ntlm2-host-utf8", 1, false, 3);
    assert_response(&o[0], 200);
}

/// The host name holds "€" (above U+00FF, looked up as `?`): "localhost".
#[test]
fn http_407ntlm2_host_euro() {
    let o = run("http-407ntlm2-host-euro", 1, false, 3);
    assert_response(&o[0], 200);
}

/// The host name holds U+D800 in modified UTF-8 (looked up as `?`): "localhost".
#[test]
fn http_407ntlm2_host_surrogate() {
    let o = run("http-407ntlm2-host-surrogate", 1, false, 3);
    assert_response(&o[0], 200);
}

/// The host name holds U+0000 in modified UTF-8 (`C0 80`), which the lookup refuses:
/// "localhost".
#[test]
fn http_407ntlm2_host_nul() {
    let o = run("http-407ntlm2-host-nul", 1, false, 3);
    assert_response(&o[0], 200);
}

/// The host name `hst\xe2` (a lead byte cut by the end): "hstâ", found under the same bytes.
#[test]
fn http_407ntlm2_host_cut() {
    let o = run("http-407ntlm2-host-cut", 1, false, 3);
    assert_response(&o[0], 200);
}

/// The host name holds the UTF-8 bytes of "é", and a hosts entry names `h\xe9st`: the decoded
/// "hést" is found there and sent.
#[test]
fn http_407ntlm2_host_utf8_hosts() {
    let o = run("http-407ntlm2-host-utf8-hosts", 1, false, 3);
    assert_response(&o[0], 200);
}

/// The host name `h\x80st` (a lone continuation byte): the name is "h\u{80}s", which is not
/// found, so "localhost".
#[test]
fn http_407ntlm2_host_cont() {
    let o = run("http-407ntlm2-host-cont", 1, false, 3);
    assert_response(&o[0], 200);
}

/// The same with hosts entries for `h?st`, `hst` and `h??st`, none of which is the name:
/// "localhost".
#[test]
fn http_407ntlm2_host_cont_hosts() {
    let o = run("http-407ntlm2-host-cont-hosts", 1, false, 3);
    assert_response(&o[0], 200);
}

/// The same with a hosts entry for `h\x80s`: the name "h\u{80}s" is found and sent.
#[test]
fn http_407ntlm2_host_cont_trunc() {
    let o = run("http-407ntlm2-host-cont-trunc", 1, false, 3);
    assert_response(&o[0], 200);
}

/// The host name holds a four-byte UTF-8 sequence (`F0 9F 98 80`): the name is
/// "h\u{f0}\u{9f}\u{98}", which is not found, so "localhost".
#[test]
fn http_407ntlm2_host_four() {
    let o = run("http-407ntlm2-host-four", 1, false, 3);
    assert_response(&o[0], 200);
}

/// The same with hosts entries for seven other forms (`h?st` and so on), none of which is the
/// name: "localhost".
#[test]
fn http_407ntlm2_host_four_hosts() {
    let o = run("http-407ntlm2-host-four-hosts", 1, false, 3);
    assert_response(&o[0], 200);
}

/// The same with a hosts entry for `h\xf0\x9f\x98`: the name "h\u{f0}\u{9f}\u{98}" is found
/// and sent.
#[test]
fn http_407ntlm2_host_four_trunc() {
    let o = run("http-407ntlm2-host-four-trunc", 1, false, 3);
    assert_response(&o[0], 200);
}

/// `blaze%5Cuser` in the proxy URL: domain BLAZE, user `user`.
#[test]
fn http_407ntlm2_domain() {
    let o = run("http-407ntlm2-domain", 1, false, 3);
    assert_response(&o[0], 200);
}

#[test]
fn http_407ntlm2_refused() {
    let o = run("http-407ntlm2-refused", 1, false, 39);
    assert_response(&o[0], 407);
}

/// Negotiate is skipped (no Kerberos credentials); Digest (MD5) is chosen next and cannot answer:
/// the 407 is the response.
#[test]
fn http_407multi() {
    let o = run("http-407multi", 1, false, 1);
    assert_response(&o[0], 407);
}

#[test]
fn http_enc_pct() {
    let o = run("http-enc-pct", 1, false, 1);
    assert_response(&o[0], 200);
}

#[test]
fn http_enc_raw() {
    let o = run("http-enc-raw", 1, false, 1);
    assert_response(&o[0], 200);
}

/// After a 407 the JDK's own value (ISO-8859-1 of the Unicode credentials) replaces Bazel's
/// (the internal bytes) in place.
#[test]
fn http_enc_raw_407() {
    let o = run("http-enc-raw-407", 1, false, 2);
    assert_response(&o[0], 200);
}

/// The cached answer replaces Bazel's header on the next download through the same proxy.
#[test]
fn http_enc_raw_407_twice() {
    let o = run("http-enc-raw-407-twice", 1, false, 3);
    assert_response(&o[0], 200);
    assert_response(&o[1], 200);
}

#[test]
fn http_enc_raw_utf8() {
    let o = run("http-enc-raw-utf8", 1, false, 2);
    assert_response(&o[0], 200);
}

#[test]
fn http_cache_evict() {
    let o = run("http-cache-evict", 1, false, 22);
    assert_response(&o[0], 200);
    assert_response(&o[1], 407);
}

// --- SOCKS proxies (socks://, socks4://, socks5://) -----------------------------------------

/// What the scripted SOCKS server saw: for each connection, in order of acceptance, every
/// byte before the tunnel, and the HTTP request heads sent through tunnels.
#[derive(Default)]
struct SocksLog {
    socks: Vec<(usize, Vec<u8>)>,
    requests: Vec<Vec<u8>>,
}

/// Reads exactly `n` bytes, keeping them in `pre` (the bytes before the tunnel).
fn socks_read(stream: &mut TcpStream, pre: &mut Vec<u8>, n: usize) -> Option<Vec<u8>> {
    let mut buf = vec![0u8; n];
    stream.read_exact(&mut buf).ok()?;
    pre.extend_from_slice(&buf);
    Some(buf)
}

fn socks_read_until_nul(stream: &mut TcpStream, pre: &mut Vec<u8>) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let b = socks_read(stream, pre, 1)?;
        if b[0] == 0 {
            return Some(out);
        }
        out.push(b[0]);
    }
}

/// Through a granted CONNECT: a TLS ClientHello ends the connection; HTTP heads are recorded and
/// answered with "hello\n" until the client closes (as `scripts/proxy/fake-socks` does).
fn socks_tunnel(mut client: TcpStream, log: &Mutex<SocksLog>) {
    let mut first = [0u8; 1];
    if client.read_exact(&mut first).is_err() {
        return;
    }
    if first[0] == 0x16 {
        let mut buf = [0u8; 4096];
        let _ = client.read(&mut buf);
        let _ = client.shutdown(Shutdown::Both);
        return;
    }
    let mut head = first.to_vec();
    loop {
        while !head.ends_with(b"\r\n\r\n") {
            let mut byte = [0u8; 1];
            match client.read(&mut byte) {
                Ok(1) => head.push(byte[0]),
                _ => return,
            }
        }
        log.lock().unwrap().requests.push(std::mem::take(&mut head));
        if client
            .write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\nContent-Type: text/plain\r\n\r\nhello\n",
            )
            .is_err()
        {
            return;
        }
    }
}

/// `v4reject`: the 8-byte SOCKS4 reply CD 91 (request rejected), then whatever the client sends
/// until it closes.
fn socks_reject_v4(client: &mut TcpStream, pre: &mut Vec<u8>) {
    let mut reply = vec![0u8, 0x5b];
    reply.extend_from_slice(&[0; 6]);
    if client.write_all(&reply).is_ok() {
        let mut rest = Vec::new();
        let _ = client.read_to_end(&mut rest);
        pre.extend_from_slice(&rest);
    }
}

/// One connection of the scripted SOCKS server, answered by `spec` (`scripts/proxy/fake-socks
/// help`). The bytes received before the tunnel go to the log; a granted CONNECT continues in
/// [`socks_tunnel`].
fn socks_serve(mut client: TcpStream, spec: &str, conn: usize, log: &Arc<Mutex<SocksLog>>) {
    let _ = client.set_read_timeout(Some(Duration::from_secs(10)));
    let mut pre = Vec::new();
    let granted = (|| -> Option<bool> {
        let first = socks_read(&mut client, &mut pre, 1)?;
        if first[0] == 4 {
            let rest = socks_read(&mut client, &mut pre, 7)?;
            let (port, ip) = (&rest[1..3], &rest[3..7]);
            socks_read_until_nul(&mut client, &mut pre)?;
            if ip[..3] == [0, 0, 0] && ip[3] != 0 {
                // SOCKS 4a: the domain name follows the user id.
                socks_read_until_nul(&mut client, &mut pre)?;
            }
            if spec == "v4reject" {
                socks_reject_v4(&mut client, &mut pre);
                return Some(false);
            }
            if spec != "v4ok" {
                return Some(false);
            }
            let mut reply = vec![0u8, 0x5a];
            reply.extend_from_slice(port);
            reply.extend_from_slice(ip);
            client.write_all(&reply).ok()?;
            return Some(true);
        }
        if first[0] != 5 {
            return Some(false);
        }
        let n = socks_read(&mut client, &mut pre, 1)?;
        socks_read(&mut client, &mut pre, n[0] as usize)?;
        if spec == "v4ok" {
            return Some(false);
        }
        if spec == "v4reject" {
            socks_reject_v4(&mut client, &mut pre);
            return Some(false);
        }
        if spec == "v5none" {
            client.write_all(&[5, 0xff]).ok()?;
            // Wait for the client to close.
            let mut rest = Vec::new();
            let _ = client.read_to_end(&mut rest);
            pre.extend_from_slice(&rest);
            return Some(false);
        }
        let method = if spec.starts_with("v5userpass") { 2 } else { 0 };
        client.write_all(&[5, method]).ok()?;
        if method == 2 {
            socks_read(&mut client, &mut pre, 1)?;
            let ulen = socks_read(&mut client, &mut pre, 1)?;
            socks_read(&mut client, &mut pre, ulen[0] as usize)?;
            let plen = socks_read(&mut client, &mut pre, 1)?;
            socks_read(&mut client, &mut pre, plen[0] as usize)?;
            if spec == "v5userpass-fail" {
                let _ = client.write_all(&[1, 1]);
                return Some(false);
            }
            client.write_all(&[1, 0]).ok()?;
        }
        let head = socks_read(&mut client, &mut pre, 4)?;
        match head[3] {
            1 => {
                socks_read(&mut client, &mut pre, 4)?;
            }
            3 => {
                let n = socks_read(&mut client, &mut pre, 1)?;
                socks_read(&mut client, &mut pre, n[0] as usize)?;
            }
            4 => {
                socks_read(&mut client, &mut pre, 16)?;
            }
            _ => return Some(false),
        }
        socks_read(&mut client, &mut pre, 2)?;
        let rep = if spec == "v5refused" { 5 } else { 0 };
        client.write_all(&[5, rep, 0, 1, 0, 0, 0, 0, 0, 0]).ok()?;
        Some(rep == 0)
    })();
    log.lock().unwrap().socks.push((conn, pre));
    if granted == Some(true) {
        socks_tunnel(client, log);
    } else {
        let _ = client.shutdown(Shutdown::Both);
    }
}

/// The scripted SOCKS server: connection C is answered by the C-th spec (the last repeats).
/// Returns its port and what it saw.
fn fake_socks(specs: Vec<String>) -> (u16, Arc<Mutex<SocksLog>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let log = Arc::new(Mutex::new(SocksLog::default()));
    let recorded = log.clone();
    std::thread::spawn(move || {
        for (i, socket) in listener.incoming().enumerate() {
            let Ok(client) = socket else { return };
            let spec = specs[(i + 1).min(specs.len()) - 1].clone();
            let log = recorded.clone();
            std::thread::spawn(move || socks_serve(client, &spec, i + 1, &log));
        }
    });
    (port, log)
}

/// The oracle's `cC.socks` files of `name`, in connection order (only the first three are kept).
fn oracle_socks(name: &str) -> Vec<Vec<u8>> {
    let mut files: Vec<(usize, PathBuf)> = std::fs::read_dir(data_dir(name))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter_map(|p| {
            let file = p.file_name()?.to_str()?.to_string();
            let n = file
                .strip_prefix('c')?
                .strip_suffix(".socks")?
                .parse()
                .ok()?;
            Some((n, p))
        })
        .collect();
    files.sort();
    files
        .into_iter()
        .map(|(_, p)| std::fs::read(p).unwrap())
        .collect()
}

/// The number of connections the oracle's SOCKS server accepted (`events.txt`).
fn oracle_connections(name: &str) -> usize {
    std::fs::read_to_string(data_dir(name).join("events.txt"))
        .unwrap()
        .lines()
        .filter(|l| l.starts_with("accept "))
        .count()
}

/// Runs `opens` connection objects through the scenario's SOCKS proxy in a fresh JVM state
/// with the recording's system properties (`startup-options.txt` where present:
/// `-Duser.name=socksuser`, which the JDK sends as the SOCKS user name, and `-DsocksProxyVersion`
/// where given), and checks every
/// byte each connection sent before its tunnel, the HTTP request heads through the tunnels and
/// the number of connections against the oracle's.
///
/// PORT: the recordings ran the oracle with `--host_jvm_args=-D...`; a JVM started with them has
/// them as system properties before anything runs, which is what setting them in the fresh
/// state does. A target host under `.invalid` (RFC 6761: never resolves; recorded in a network
/// namespace with loopback only) is marked as unknown to the resolver, so no lookup is made.
fn run_socks(
    name: &str,
    opens: usize,
    expected_connections: usize,
    expected_requests: usize,
) -> Vec<Outcome> {
    let s = scenario(name);
    // `socks:<spec>[,<spec>...]` (the scenario splits the field at commas).
    let specs: Vec<String> = s
        .responses
        .join(",")
        .strip_prefix("socks:")
        .expect("a SOCKS scenario")
        .split(',')
        .map(str::to_string)
        .collect();
    let (port, log) = fake_socks(specs);
    let state = JvmNetState::new();
    for url in &s.urls {
        if let Some(host) = JavaUri::create(url).unwrap().get_host()
            && host.ends_with(".invalid")
        {
            state.set_unresolvable_host(host);
        }
    }
    let options =
        std::fs::read_to_string(data_dir(name).join("startup-options.txt")).unwrap_or_default();
    for option in options.lines() {
        let property = option
            .strip_prefix("--host_jvm_args=-D")
            .unwrap_or_else(|| panic!("{option}"));
        let (key, value) = property.split_once('=').unwrap();
        state.put_property_if_absent(key, value);
    }
    let outcomes = open_all(&state, &s, port, &vec![opens; s.urls.len()]);
    // Let the server record a connection the client has just closed.
    std::thread::sleep(Duration::from_millis(200));
    let mut log = log.lock().unwrap();
    log.socks.sort();
    let got: Vec<Vec<u8>> = log.socks.iter().map(|(_, b)| b.clone()).collect();
    assert_eq!(got.len(), expected_connections, "{got:?}");
    assert_eq!(oracle_connections(name), expected_connections);
    let oracle = oracle_socks(name);
    let compared = got.len().min(oracle.len());
    assert_eq!(got[..compared], oracle[..compared]);
    let requests = &log.requests;
    assert_eq!(requests.len(), expected_requests, "{requests:?}");
    assert!(s.oracle_requests.len() >= requests.len());
    assert_eq!(requests[..], s.oracle_requests[..requests.len()]);
    outcomes
}

/// An error after the tunnel was granted: the TLS handshake the server ended (its text is
/// rustls's, not the JDK's "Remote host terminated the handshake", and is not compared).
fn assert_tls_failed(o: &Outcome) {
    assert!(matches!(o, Outcome::Error(_)), "{o:?}");
}

fn assert_error(o: &Outcome, message: &str) {
    match o {
        Outcome::Error(m) => assert_eq!(m, message),
        other => panic!("{other:?}"),
    }
}

/// SOCKS5 without a login: the greeting offers methods 00 and 02, the CONNECT names the address
/// the client resolved itself (127.0.0.1, ATYP 01), and the plain HTTP request follows inside.
#[test]
fn http_socks5_noauth() {
    let o = run_socks("http-socks5-noauth", 1, 1, 1);
    assert_response(&o[0], 200);
}

/// `socks://` is the same `Proxy.Type.SOCKS` as `socks5://`.
#[test]
fn http_socks_noauth() {
    let o = run_socks("http-socks-noauth", 1, 1, 1);
    assert_response(&o[0], 200);
}

/// `socks4://` still speaks SOCKS5: the scheme does not choose the version.
#[test]
fn http_socks4_noauth() {
    let o = run_socks("http-socks4-noauth", 1, 1, 1);
    assert_response(&o[0], 200);
}

/// The proxy URL's credentials do not reach the SOCKS server: the JDK asks the default
/// `Authenticator` as a server request, ProxyHelper's answers proxy requests only, and the JDK
/// sends `user.name` with an empty password. Bazel's `Proxy-Authorization` goes to the origin
/// inside the tunnel.
#[test]
fn http_socks5_userpass() {
    let o = run_socks("http-socks5-userpass", 1, 1, 1);
    assert_response(&o[0], 200);
}

#[test]
fn http_socks5_userpass_nocreds() {
    let o = run_socks("http-socks5-userpass-nocreds", 1, 1, 1);
    assert_response(&o[0], 200);
}

/// A refused username/password: "SOCKS : authentication failed" for every connection object
/// (8 per HttpConnector call, 6 download attempts).
#[test]
fn http_socks5_userpass_fail() {
    let o = run_socks("http-socks5-userpass-fail", 48, 48, 0);
    for x in &o {
        assert_error(x, "SOCKS : authentication failed");
    }
}

#[test]
fn http_socks5_none() {
    let o = run_socks("http-socks5-none", 48, 48, 0);
    for x in &o {
        assert_error(x, "SOCKS : No acceptable methods");
    }
}

#[test]
fn http_socks5_refused() {
    let o = run_socks("http-socks5-refused", 48, 48, 0);
    for x in &o {
        assert_error(x, "SOCKS: Connection refused");
    }
}

/// https: the CONNECT to 127.0.0.1:443, then TLS through the tunnel, which the server ends.
#[test]
fn https_socks5_noauth() {
    let o = run_socks("https-socks5-noauth", 8, 8, 0);
    for x in &o {
        assert_tls_failed(x);
    }
}

/// `-DsocksProxyVersion=4`: a SOCKS4 CONNECT with `user.name` as the USERID.
#[test]
fn http_socks4_v4() {
    let o = run_socks("http-socks4-v4", 1, 1, 1);
    assert_response(&o[0], 200);
}

/// A target name that does not resolve (`origin.invalid`): SOCKS5 sends the name itself (ATYP
/// 03, its length, its bytes, the port), and the request follows through the tunnel.
#[test]
fn http_socks5_domain() {
    let o = run_socks("http-socks5-domain", 1, 1, 1);
    assert_response(&o[0], 200);
}

/// A server that answers the SOCKS5 greeting as a SOCKS4 server would: the JDK falls back to
/// SOCKS4, which cannot carry a name, so the connection ends before any SOCKS4 request in an
/// `UnknownHostException` with an empty message; Bazel reports "Unknown host: " and does not
/// retry (one connection).
#[test]
fn http_socks5_v4reject_domain() {
    let o = run_socks("http-socks5-v4reject-domain", 1, 1, 0);
    match &o[0] {
        Outcome::UnknownHost(m) => assert_eq!(m, ""),
        other => panic!("{other:?}"),
    }
}

// --- Unchecked exceptions while a challenge is answered -----------------------------------------

/// The `Caused by:` lines of the oracle's crash report (`stderr.txt`), the exception that left
/// HttpConnector first, after the Skyframe and Starlark wrappers.
fn oracle_causes(name: &str) -> Vec<String> {
    std::fs::read_to_string(data_dir(name).join("stderr.txt"))
        .unwrap()
        .lines()
        .filter_map(|l| l.strip_prefix("Caused by: "))
        .map(str::to_string)
        .collect()
}

/// A crash: the panic's text is the oracle's exception chain after the
/// `Starlark$UncheckedEvalException` line of its report (each further cause on a `Caused by: `
/// line).
fn assert_crash(o: &Outcome, name: &str) {
    let causes = oracle_causes(name);
    let i = causes
        .iter()
        .position(|c| c.starts_with("net.starlark.java.eval.Starlark$UncheckedEvalException: "))
        .expect("the Starlark wrapper");
    match o {
        Outcome::Crash(text) => assert_eq!(text, &causes[i + 1..].join("\nCaused by: ")),
        other => panic!("{other:?}"),
    }
}

/// A proxy's NTLM type 2 that is not base64, through the proxy: the decoder's
/// IllegalArgumentException leaves `getResponseCode` inside a RuntimeException, which nothing
/// catches (the server crashes, exit 37).
#[test]
fn http_407ntlm_bad() {
    let o = run("http-407ntlm-bad", 1, false, 2);
    assert_crash(&o[0], "http-407ntlm-bad");
}

/// The same in a tunnel: the IllegalArgumentException leaves `connect()` as it is, and
/// HttpConnector reports its message (UnrecoverableHttpException).
#[test]
fn https_407ntlm_bad() {
    let o = run("https-407ntlm-bad", 1, false, 2);
    match &o[0] {
        Outcome::IllegalArgument(m) => assert_eq!(m, "Illegal base64 character 25"),
        other => panic!("{other:?}"),
    }
}

/// A 407 without `Proxy-Authenticate` after the type 1: a NullPointerException, wrapped by
/// `getResponseCode` through the proxy.
#[test]
fn http_407ntlm_noheader() {
    let o = run("http-407ntlm-noheader", 1, false, 2);
    assert_crash(&o[0], "http-407ntlm-noheader");
}

/// The same in a tunnel: the NullPointerException itself.
#[test]
fn https_407ntlm_noheader() {
    let o = run("https-407ntlm-noheader", 1, false, 2);
    assert_crash(&o[0], "https-407ntlm-noheader");
}

/// The Digest answer of the first download is cached; the second download's challenge has no
/// nonce, and the cached object's `setNonce(null)` throws a NullPointerException.
#[test]
fn mirror_407digest_cached_nononce() {
    let o = run("mirror-407digest-cached-nononce", 1, false, 3);
    assert_response(&o[0], 200);
    assert_crash(&o[1], "mirror-407digest-cached-nononce");
}

/// The same through a tunnel: the first download's tunnel is answered and TLS fails; its retry
/// sends the cached answer first and gets the challenge without a nonce.
#[test]
fn mirror_https_407digest_cached_nononce() {
    let o = run_opens("mirror-https-407digest-cached-nononce", &[2, 0], false, 3);
    assert_tls_after_tunnel(&o[0]);
    assert_crash(&o[1], "mirror-https-407digest-cached-nononce");
}

/// A type 2 whose target information ends past 2^31: the NTLMException, no type 3
/// ("Authentication failure", retried); the retry's type 2 is the same and gets no answer, so
/// the 407 is the response.
#[test]
fn http_407ntlm2big() {
    let o = run("http-407ntlm2big", 2, false, 3);
    assert_error(&o[0], "Authentication failure");
    assert_response(&o[1], 407);
}
