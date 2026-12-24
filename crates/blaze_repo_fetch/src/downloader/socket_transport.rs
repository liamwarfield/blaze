//! The default [`HttpTransport`]: one HTTP/1.1 GET over a TCP or TLS (rustls, webpki roots)
//! connection, with the body framing of the JDK's `HttpURLConnection`.
//!
//! PORT: Java uses `java.net.HttpURLConnection` (the JDK's http protocol handler), which is not
//! part of Bazel's sources. This module stands in for it and keeps what `HttpConnector`,
//! `RetryingInputStream` and `CheckContentLengthInputStream` rely on:
//!
//! - a body with `Content-Length` that the server cuts short ends normally (`MeteredStream`
//!   returns -1), so `CheckContentLengthInputStream` reports the mismatch;
//! - a chunked body that ends before its terminating chunk and trailer is
//!   `IOException("Premature EOF")` (`sun.net.www.http.ChunkedInputStream`), so the truncated
//!   bytes are never taken for a complete response. (The `ureq` 2 transport this replaces
//!   returned end of stream for a body cut inside a chunk; review 2026-11-18 round 2, N1.)
//!
//! Each request uses its own connection (no keep-alive pool), except the type 3 message of an
//! NTLM exchange, which goes on the connection of its type 1 as in the JDK.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};

use super::http_connector::{HttpTransport, UrlConnection};
use super::jdk_http_auth::{
    AuthError, AuthenticationInfo, JDK_USER_AGENT, JavaUnchecked, JvmNetState, MAX_REDIRECTS,
    PROXY_AUTHORIZATION, filter_ntlm_responses,
};
use super::proxy_helper::{ProxyInfo, ProxyType};
use super::streams::InputStream;
use blaze_util::string_encoding::latin1_encode_lossy;

use crate::errors::{IoException, IoExceptionKind};
use crate::uri::JavaUri;

/// The default transport.
pub struct SocketTransport;

/// Limits on the response head (the JDK has no fixed ones; these only bound memory).
const MAX_HEADER_LINE: usize = 100 * 1024;
const MAX_HEADER_COUNT: usize = 1000;
/// `ChunkedInputStream.MAX_CHUNK_HEADER_SIZE`.
const MAX_CHUNK_HEADER_SIZE: usize = 2050;

enum Connection {
    Plain(TcpStream),
    Tls(Box<StreamOwned<ClientConnection, TcpStream>>),
}

impl Read for Connection {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Connection::Plain(s) => s.read(buf),
            Connection::Tls(s) => s.read(buf),
        }
    }
}

impl Write for Connection {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Connection::Plain(s) => s.write(buf),
            Connection::Tls(s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Connection::Plain(s) => s.flush(),
            Connection::Tls(s) => s.flush(),
        }
    }
}

/// The TLS client configuration: the Mozilla root program's CAs (`webpki-roots`), TLS 1.2 and
/// 1.3. See docs/decisions.md (2026-11-18, TLS trust).
fn tls_config() -> Result<Arc<ClientConfig>, IoException> {
    static CONFIG: OnceLock<Result<Arc<ClientConfig>, String>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let roots = RootCertStore {
                roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
            };
            let config = ClientConfig::builder_with_provider(Arc::new(
                rustls::crypto::ring::default_provider(),
            ))
            .with_safe_default_protocol_versions()
            .map_err(|e| e.to_string())?
            .with_root_certificates(roots)
            .with_no_client_auth();
            Ok(Arc::new(config))
        })
        .clone()
        .map_err(|m| IoException::of(IoExceptionKind::SSLException, m))
}

/// Maps a socket or TLS error to the Java exception class `HttpConnector` distinguishes.
fn map_io_error(e: &io::Error, connecting: bool) -> IoException {
    if let Some(inner) = e.get_ref() {
        if let Some(e) = inner.downcast_ref::<IoException>() {
            return e.clone();
        }
        if let Some(tls) = inner.downcast_ref::<rustls::Error>() {
            return IoException::of(IoExceptionKind::SSLException, tls.to_string());
        }
    }
    match e.kind() {
        io::ErrorKind::ConnectionRefused => {
            IoException::of(IoExceptionKind::ConnectException, "Connection refused")
        }
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => IoException::of(
            IoExceptionKind::SocketTimeoutException,
            if connecting {
                "Connect timed out"
            } else {
                "Read timed out"
            },
        ),
        io::ErrorKind::ConnectionReset => {
            IoException::of(IoExceptionKind::SocketException, "Connection reset")
        }
        io::ErrorKind::ConnectionAborted | io::ErrorKind::BrokenPipe => {
            IoException::of(IoExceptionKind::SocketException, e.to_string())
        }
        _ => IoException::new(e.to_string()),
    }
}

fn timeout(millis: i32) -> Duration {
    Duration::from_millis(millis.max(1) as u64)
}

/// The host of a URI without the brackets of an IPv6 literal.
fn connect_host(host: &str) -> &str {
    host.strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host)
}

fn connect_tcp(
    host: &str,
    port: u16,
    connect_timeout_ms: i32,
    read_timeout_ms: i32,
) -> Result<TcpStream, IoException> {
    let host = connect_host(host);
    let unknown_host = || IoException::of(IoExceptionKind::UnknownHostException, host.to_string());
    let addrs: Vec<_> = (host, port)
        .to_socket_addrs()
        .map_err(|_| unknown_host())?
        .collect();
    // The JDK connects to one address, `InetAddress.getByName(host)`: the first one in the
    // resolver's order with IPv4 addresses first (`java.net.preferIPv6Addresses` is false by
    // default). It does not try the others.
    let addr = addrs
        .iter()
        .find(|a| a.is_ipv4())
        .or_else(|| addrs.first())
        .ok_or_else(unknown_host)?;
    let stream = TcpStream::connect_timeout(addr, timeout(connect_timeout_ms))
        .map_err(|e| map_io_error(&e, true))?;
    stream
        .set_read_timeout(Some(timeout(read_timeout_ms)))
        .and_then(|()| stream.set_write_timeout(Some(timeout(read_timeout_ms))))
        .map_err(|e| map_io_error(&e, true))?;
    let _ = stream.set_nodelay(true);
    Ok(stream)
}

/// One line of the response head, without its line terminator. `Ok(None)` at end of stream.
fn read_head_line(reader: &mut impl BufRead) -> Result<Option<String>, IoException> {
    let mut line = Vec::new();
    let n = reader
        .by_ref()
        .take(MAX_HEADER_LINE as u64 + 1)
        .read_until(b'\n', &mut line)
        .map_err(|e| map_io_error(&e, false))?;
    if n == 0 {
        return Ok(None);
    }
    if line.len() > MAX_HEADER_LINE {
        return Err(IoException::new("HTTP header line is too long"));
    }
    if line.last() == Some(&b'\n') {
        line.pop();
        if line.last() == Some(&b'\r') {
            line.pop();
        }
    }
    // Header bytes are ISO-8859-1 in Java; one char per byte.
    Ok(Some(line.iter().map(|&b| b as char).collect()))
}

/// The status line and header fields of a response.
///
/// Public for the HTTP remote cache (`blaze_remote::http`), which reads its responses with this
/// stack.
#[derive(Debug)]
pub struct ResponseHead {
    /// The first line as received (one char per byte).
    pub status_line: String,
    pub code: i32,
    pub message: String,
    /// Lower-cased names, in order.
    pub headers: Vec<(String, String)>,
}

impl ResponseHead {
    /// All values of a header (lower-case name), in order.
    pub fn header_values(&self, name: &str) -> Vec<String> {
        self.headers
            .iter()
            .filter(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
            .collect()
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .rev()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
}

pub fn read_response_head(reader: &mut impl BufRead) -> Result<ResponseHead, IoException> {
    // The JDK: "Unexpected end of file from server" (a SocketException) when the connection
    // closes before a status line.
    let unexpected_eof = || {
        IoException::of(
            IoExceptionKind::SocketException,
            "Unexpected end of file from server",
        )
    };
    let status_line = read_head_line(reader)?.ok_or_else(unexpected_eof)?;
    let mut parts = status_line.splitn(3, ' ');
    let version = parts.next().unwrap_or("");
    // Java `String.trim()` strips chars <= ' ' only (not U+0085 or U+00A0, chars of the
    // Latin-1-decoded line).
    let java_trim = |s: &str| s.trim_matches(|c: char| c <= ' ').to_string();
    let code = parts.next().and_then(|c| java_trim(c).parse::<i32>().ok());
    let (Some(code), true) = (code, version.starts_with("HTTP/")) else {
        return Err(IoException::new(format!(
            "Invalid Http response: {status_line}"
        )));
    };
    let message = java_trim(parts.next().unwrap_or(""));
    // Names with the untrimmed text after the colon; `None` is a line without a colon, which
    // `MessageHeader` keeps under a null key (nothing looks those up).
    let mut raw: Vec<(Option<String>, String)> = Vec::new();
    loop {
        let line = read_head_line(reader)?.ok_or_else(unexpected_eof)?;
        if line.is_empty() {
            break;
        }
        // sun.net.www.MessageHeader.mergeHeader: a line that starts with a character <= ' '
        // continues the previous header; the line break and that first character become one
        // space.
        if line.as_bytes()[0] <= b' '
            && let Some((_, value)) = raw.last_mut()
        {
            value.push(' ');
            value.push_str(&line[1..]);
            continue;
        }
        if raw.len() >= MAX_HEADER_COUNT {
            return Err(IoException::new("Too many HTTP header fields"));
        }
        match line.split_once(':') {
            Some((name, value)) => raw.push((Some(name.to_string()), value.to_string())),
            None => raw.push((None, line)),
        }
    }
    // mergeHeader trims characters <= ' ' around the value (and the name's end).
    let trim = |s: &str| s.trim_matches(|c: char| c <= ' ').to_string();
    let headers = raw
        .into_iter()
        .filter_map(|(name, value)| Some((trim(&name?).to_ascii_lowercase(), trim(&value))))
        .collect();
    Ok(ResponseHead {
        status_line,
        code,
        message,
        headers,
    })
}

/// How the end of the body is found (RFC 9112 section 6.3, as the JDK applies it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyFraming {
    /// No body (1xx, 204, 304).
    Empty,
    /// `Content-Length` bytes remain.
    Fixed(u64),
    /// `Transfer-Encoding: chunked`.
    Chunked(ChunkState),
    /// Until the server closes the connection.
    UntilClose,
    /// End of stream was returned.
    Done,
}

/// The position inside a chunked body (`ChunkedInputStream`'s states).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChunkState {
    /// At a chunk-size line.
    AwaitingChunkHeader,
    /// Inside chunk data with this many bytes left.
    ReadingChunk(u64),
    /// At the CRLF that follows chunk data.
    AwaitingChunkEol,
    /// After the last chunk, at the trailer fields.
    AwaitingTrailers,
}

/// The response body with its transfer framing removed.
///
/// PORT: the JDK's `HttpInputStream` over `MeteredStream` (fixed length), `ChunkedInputStream`
/// (chunked) or the socket stream (until close).
pub struct BodyStream<R: Read + Send> {
    reader: Option<BufReader<R>>,
    framing: BodyFraming,
}

fn premature_eof() -> IoException {
    // sun.net.www.http.ChunkedInputStream.readAheadBlocking: `throw new IOException("Premature
    // EOF")` when the underlying stream ends before the chunked body is complete.
    IoException::new("Premature EOF")
}

impl<R: Read + Send> BodyStream<R> {
    pub fn new(reader: BufReader<R>, framing: BodyFraming) -> Self {
        BodyStream {
            reader: Some(reader),
            framing,
        }
    }

    /// The framing left to read ([`BodyFraming::Done`] once the body has ended).
    pub fn framing(&self) -> BodyFraming {
        self.framing
    }

    /// The connection, for a next request on it once the body has ended; `None` after
    /// `close`.
    pub fn into_reader(self) -> Option<BufReader<R>> {
        self.reader
    }

    /// A chunked body read from `source` (for tests of the framing).
    #[cfg(test)]
    fn chunked(source: R) -> Self {
        BodyStream::new(
            BufReader::new(source),
            BodyFraming::Chunked(ChunkState::AwaitingChunkHeader),
        )
    }

    /// Reads from the connection. A TLS peer that closes without `close_notify` and a reset
    /// after the last byte are reported as end of stream; the framing decides whether the body
    /// was complete.
    fn read_raw(reader: &mut BufReader<R>, buf: &mut [u8]) -> Result<usize, IoException> {
        loop {
            match reader.read(buf) {
                Ok(n) => return Ok(n),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(0),
                Err(e) => return Err(map_io_error(&e, false)),
            }
        }
    }

    /// The bytes up to and including the next LF (`processRaw` scans the raw buffer for
    /// `'\n'`). End of stream before the LF is `Premature EOF`. `max` is the JDK's limit for a
    /// chunk header (`MAX_CHUNK_HEADER_SIZE`); the JDK has none for a trailer line.
    fn read_chunk_line(
        reader: &mut BufReader<R>,
        max: Option<usize>,
    ) -> Result<Vec<u8>, IoException> {
        let mut line = Vec::new();
        loop {
            let mut byte = [0u8; 1];
            if Self::read_raw(reader, &mut byte)? == 0 {
                return Err(premature_eof());
            }
            line.push(byte[0]);
            if byte[0] == b'\n' {
                return Ok(line);
            }
            if max.is_some_and(|max| line.len() >= max) {
                return Err(IoException::new("Chunk header too long"));
            }
        }
    }

    // Java: sun/net/www/http/ChunkedInputStream.java ChunkedInputStream.processRaw (JDK 25.0.2, the embedded JDK; read from the class file)
    fn read_chunked(
        reader: &mut BufReader<R>,
        state: &mut ChunkState,
        buf: &mut [u8],
    ) -> Result<usize, IoException> {
        loop {
            match *state {
                // STATE_AWAITING_CHUNK_HEADER
                ChunkState::AwaitingChunkHeader => {
                    // The chunk-size line, up to its LF.
                    let header = Self::read_chunk_line(reader, Some(MAX_CHUNK_HEADER_SIZE))?;
                    // Its leading hex digits are the size (read as a base-16 int); a chunk
                    // extension after them is not looked at.
                    let digits = header.iter().take_while(|b| b.is_ascii_hexdigit()).count();
                    let size = std::str::from_utf8(&header[..digits])
                        .ok()
                        .and_then(|s| i32::from_str_radix(s, 16).ok())
                        .ok_or_else(|| IoException::new("Bogus chunk size"))?;
                    *state = if size > 0 {
                        ChunkState::ReadingChunk(size as u64)
                    } else {
                        ChunkState::AwaitingTrailers
                    };
                }
                // STATE_READING_CHUNK
                ChunkState::ReadingChunk(remaining) => {
                    let want = buf.len().min(remaining.min(usize::MAX as u64) as usize);
                    let n = Self::read_raw(reader, &mut buf[..want])?;
                    if n == 0 {
                        // The connection ended inside a chunk.
                        return Err(premature_eof());
                    }
                    let remaining = remaining - n as u64;
                    *state = if remaining == 0 {
                        ChunkState::AwaitingChunkEol
                    } else {
                        ChunkState::ReadingChunk(remaining)
                    };
                    return Ok(n);
                }
                // STATE_AWAITING_CHUNK_EOL: the two bytes after the chunk are CR LF.
                ChunkState::AwaitingChunkEol => {
                    let mut eol = [0u8; 2];
                    let mut got = 0;
                    while got < 2 {
                        let n = Self::read_raw(reader, &mut eol[got..])?;
                        if n == 0 {
                            return Err(premature_eof());
                        }
                        got += n;
                    }
                    if eol[0] != b'\r' {
                        return Err(IoException::new("missing CR"));
                    }
                    if eol[1] != b'\n' {
                        return Err(IoException::new("missing LF"));
                    }
                    *state = ChunkState::AwaitingChunkHeader;
                }
                // STATE_AWAITING_TRAILERS
                ChunkState::AwaitingTrailers => {
                    let line = Self::read_chunk_line(reader, None)?;
                    // The line without its LF.
                    let line = &line[..line.len() - 1];
                    if line.last() != Some(&b'\r') {
                        return Err(IoException::new("LF should be proceeded by CR"));
                    }
                    // Stream done (an empty line).
                    if line.len() == 1 {
                        return Ok(0);
                    }
                    // PORT: the JDK adds a trailer field to the response headers; the
                    // headers were handed out before the body, and Bazel reads no trailer.
                    if !line.contains(&b':') {
                        return Err(IoException::new(
                            "Malformed tailer - format should be key:value",
                        ));
                    }
                }
            }
        }
    }
}

impl<R: Read + Send> InputStream for BodyStream<R> {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, IoException> {
        let Some(reader) = &mut self.reader else {
            return Err(IoException::new("Stream closed"));
        };
        if buf.is_empty() {
            return Ok(0);
        }
        let n = match &mut self.framing {
            BodyFraming::Empty | BodyFraming::Done => 0,
            BodyFraming::Fixed(remaining) => {
                let want = buf.len().min((*remaining).min(usize::MAX as u64) as usize);
                // A short body ends normally (MeteredStream); CheckContentLengthInputStream
                // compares the count with Content-Length.
                let n = Self::read_raw(reader, &mut buf[..want])?;
                *remaining -= n as u64;
                if *remaining == 0 {
                    self.framing = BodyFraming::Done;
                }
                n
            }
            BodyFraming::Chunked(state) => Self::read_chunked(reader, state, buf)?,
            BodyFraming::UntilClose => Self::read_raw(reader, buf)?,
        };
        if n == 0 {
            self.framing = BodyFraming::Done;
        }
        Ok(n)
    }

    fn close(&mut self) -> Result<(), IoException> {
        self.reader = None;
        Ok(())
    }
}

/// The request target and `Host` value of `url`.
fn request_target(url: &JavaUri, absolute: bool) -> String {
    if absolute {
        // Through an HTTP proxy: the absolute form, without the fragment.
        let s = url.as_str();
        return s.split('#').next().unwrap_or(s).to_string();
    }
    let path = match url.get_raw_path() {
        Some(p) if !p.is_empty() => p,
        _ => "/",
    };
    match url.get_raw_query() {
        Some(q) => format!("{path}?{q}"),
        None => path.to_string(),
    }
}

fn host_header(host: &str, port: i32, default_port: u16) -> String {
    if port < 0 || port == default_port as i32 {
        host.to_string()
    } else {
        format!("{host}:{port}")
    }
}

/// The address of an HTTP proxy.
fn proxy_address(proxy: &ProxyInfo) -> Result<(&str, u16), IoException> {
    let proxy_host = proxy.hostname.as_deref().unwrap_or("");
    let proxy_port = u16::try_from(proxy.port)
        .map_err(|_| IoException::new(format!("proxy port out of range: {}", proxy.port)))?;
    Ok((proxy_host, proxy_port))
}

// The SOCKS protocol's numbers: versions, methods and the CONNECT command (RFC 1928 sections 3
// and 4, RFC 1929 section 2), address types (RFC 1928 section 5), reply codes (RFC 1928
// section 6); SOCKS4 (the SOCKS 4 protocol document, "SOCKS: A protocol for TCP proxy across
// firewalls").
// Java: java/net/SocksConsts.java:32 SocksConsts (JDK 25.0.1)
const SOCKS_PROTO_VERS4: u8 = 4;
const SOCKS_PROTO_VERS: u8 = 5;
const SOCKS_NO_AUTH: u8 = 0;
const SOCKS_USER_PASSW: u8 = 2;
/// RFC 1928 section 3, X'FF' (the JDK compares the byte as signed -1).
const SOCKS_NO_METHODS: u8 = 0xff;
const SOCKS_CONNECT: u8 = 1;
const SOCKS_IPV4: u8 = 1;
const SOCKS_DOMAIN_NAME: u8 = 3;
const SOCKS_IPV6: u8 = 4;
const SOCKS_REQUEST_OK: u8 = 0;
const SOCKS_GENERAL_FAILURE: u8 = 1;
const SOCKS_NOT_ALLOWED: u8 = 2;
const SOCKS_NET_UNREACHABLE: u8 = 3;
const SOCKS_HOST_UNREACHABLE: u8 = 4;
const SOCKS_CONN_REFUSED: u8 = 5;
const SOCKS_TTL_EXPIRED: u8 = 6;
const SOCKS_CMD_NOT_SUPPORTED: u8 = 7;
const SOCKS_ADDR_TYPE_NOT_SUP: u8 = 8;

fn socket_exception(message: &str) -> IoException {
    IoException::of(IoExceptionKind::SocketException, message)
}

/// The `UnknownHostException` `SocksSocketImpl.connect` throws when a SOCKS4 request would have to
/// carry a name that did not resolve. Its message is
/// `formatMsg("%s", filterSocketInfo(epoint.toString()))`, which is empty.
///
/// PORT: the text depends on the security property `jdk.includeInExceptions`. The oracle's
/// embedded JDK sets it to `hostInfoExclSocket` (its conf/security/java.security:1309), which
/// enables host details for non-socket exceptions only (Exceptions.java:252-254), so the socket
/// detail is the empty replacement (Exceptions.java:130-136) and the trimmed message is empty
/// (Exceptions.java:238). Blaze has no security properties; recorded in
/// tests/data/proxy/http-socks5-v4reject-domain ("Unknown host: " with nothing after it).
// Java: java/net/SocksSocketImpl.java:335 SocksSocketImpl.connect (JDK 25.0.1)
// Java: java/net/SocksSocketImpl.java:354 SocksSocketImpl.connect (JDK 25.0.1)
// Java: jdk/internal/util/Exceptions.java:230 Exceptions.formatMsg (JDK 25.0.1)
fn socks_unknown_host() -> IoException {
    IoException::of(IoExceptionKind::UnknownHostException, "")
}

/// An unchecked exception thrown while the 407 of a request through the proxy is answered.
/// `getInputStream0` keeps it and lets it go (HttpURLConnection.java:1723-1726);
/// `getResponseCode`, which HttpConnector calls first (HttpConnector.java:163), asks again and
/// gets it inside a new `RuntimeException` (:1320-1322), which nothing on the way catches: the
/// panic crashes the server as in Java (recorded: tests/data/proxy/http-407ntlm-bad,
/// http-407ntlm-noheader, mirror-407digest-cached-nononce). Its text is what the crash report
/// prints for that wrapper: `Throwable.toString()` of the wrapper (whose message is the cause's
/// `toString()`), then the cause on a `Caused by: ` line of its own.
// Java: sun/net/www/protocol/http/HttpURLConnection.java:1320 HttpURLConnection.getInputStream0 (JDK 25.0.1)
// Java: sun/net/www/protocol/http/HttpURLConnection.java:1723 HttpURLConnection.getInputStream0 (JDK 25.0.1)
fn unchecked_in_get_response_code(u: JavaUnchecked) -> ! {
    let cause = u.to_java_string();
    panic!("java.lang.RuntimeException: {cause}\nCaused by: {cause}")
}

/// An unchecked exception thrown while the 407 of a tunnel's `CONNECT` is answered: it leaves
/// `connect()` as it is, before `getResponseCode`. HttpConnector turns an
/// IllegalArgumentException into an UnrecoverableHttpException (HttpConnector.java:188-190;
/// here the `IllegalArgumentException` kind, which `HttpConnector.connect` maps) and rethrows any
/// other (:299): the panic crashes the server (recorded: tests/data/proxy/https-407ntlm-bad,
/// https-407ntlm-noheader, mirror-https-407digest-cached-nononce).
// Java: sun/net/www/protocol/http/HttpURLConnection.java:1944 HttpURLConnection.doTunneling0 (JDK 25.0.1)
fn unchecked_in_connect(u: JavaUnchecked) -> IoException {
    if u.class == JavaUnchecked::ILLEGAL_ARGUMENT {
        return IoException::of(IoExceptionKind::IllegalArgumentException, u.message);
    }
    panic!("{}", u.to_java_string())
}

/// `SocksSocketImpl.remainingMillis`: the time left before `deadline` (`None`: no deadline),
/// as a socket timeout (`None`: wait without a limit); `SocketTimeoutException` (no message) once
/// it has passed.
// Java: java/net/SocksSocketImpl.java:85 SocksSocketImpl.remainingMillis (JDK 25.0.1)
fn socks_remaining(deadline: Option<std::time::Instant>) -> Result<Option<Duration>, IoException> {
    match deadline {
        None => Ok(None),
        Some(d) => {
            let now = std::time::Instant::now();
            // `(int) remaining` of a positive millisecond count.
            if d > now && (d - now).as_millis() > 0 {
                Ok(Some(d - now))
            } else {
                Err(IoException::without_message(
                    IoExceptionKind::SocketTimeoutException,
                ))
            }
        }
    }
}

/// `SocksSocketImpl.readSocksReply`: fills `data` from the SOCKS server, each read limited by
/// the time left before `deadline`.
// Java: java/net/SocksSocketImpl.java:96 SocksSocketImpl.readSocksReply (JDK 25.0.1)
fn read_socks_reply(
    sock: &mut TcpStream,
    data: &mut [u8],
    deadline: Option<std::time::Instant>,
) -> Result<usize, IoException> {
    let len = data.len();
    let mut received = 0;
    while received < len {
        let remaining = socks_remaining(deadline)?;
        sock.set_read_timeout(remaining)
            .map_err(|e| map_io_error(&e, true))?;
        let count = match sock.read(&mut data[received..]) {
            Ok(n) => n,
            Err(e)
                if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::TimedOut =>
            {
                return Err(IoException::of(
                    IoExceptionKind::SocketTimeoutException,
                    "Connect timed out",
                ));
            }
            Err(e) => return Err(map_io_error(&e, false)),
        };
        if count == 0 {
            return Err(socket_exception("Malformed reply from SOCKS server"));
        }
        received += count;
    }
    // The socket's own timeout comes back in [`connect_socks`].
    Ok(received)
}

fn socks_write(sock: &mut TcpStream, bytes: &[u8]) -> Result<(), IoException> {
    sock.write_all(bytes)
        .and_then(|()| sock.flush())
        .map_err(|e| map_io_error(&e, false))
}

/// `String.getBytes(ISO_8859_1)` of an internal (Unicode) string: `?` for a char above U+00FF.
fn socks_latin1(s: &str) -> Vec<u8> {
    latin1_encode_lossy(s).into_owned()
}

/// `SocksSocketImpl.authenticate`: the answer to the method the SOCKS5 server chose. No
/// authentication needs nothing; username/password asks the default `Authenticator` and, when it
/// gives nothing, sends `user.name` with an empty password. `false` for any other method or a
/// refused username/password.
// Java: java/net/SocksSocketImpl.java:120 SocksSocketImpl.authenticate (JDK 25.0.1)
fn socks_authenticate(
    state: &JvmNetState,
    method: u8,
    sock: &mut TcpStream,
    deadline: Option<std::time::Instant>,
) -> Result<bool, IoException> {
    // Method 00: nothing further to exchange.
    if method == SOCKS_NO_AUTH {
        return Ok(true);
    }
    if method == SOCKS_USER_PASSW {
        // The JDK asks the default `Authenticator` for the SOCKS server's host and port, with
        // the scheme "SOCKS5" and the prompt "SOCKS authentication", as a server request
        // (RequestorType.SERVER). The only default
        // `Authenticator` in Bazel is ProxyHelper's, which answers RequestorType.PROXY alone and
        // has no previous one to delegate to (ProxyHelper.java:330, :336), so the answer is null:
        // the user name is `user.name` and no password is sent.
        // Java: com/google/devtools/build/lib/bazel/repository/downloader/ProxyHelper.java:330 ProxyHelper.createProxyInfo
        let user_name = state.user_name_property();
        let user = socks_latin1(&user_name);
        let mut out = vec![1u8];
        // ULEN (RFC 1929 section 2): the JDK writes the name's length in UTF-16 units, of which
        // one byte goes out.
        out.push(user_name.chars().map(char::len_utf16).sum::<usize>() as u8);
        out.extend_from_slice(&user);
        // PLEN 0: no password (RFC 1929 section 2).
        out.push(0);
        socks_write(sock, &out)?;
        let mut data = [0u8; 2];
        let i = read_socks_reply(sock, &mut data, deadline)?;
        if i != 2 || data[1] != 0 {
            // A refused username/password ends the connection (RFC 1929 section 2).
            let _ = sock.shutdown(std::net::Shutdown::Both);
            return Ok(false);
        }
        return Ok(true);
    }
    Ok(false)
}

/// `SocksSocketImpl.connectV4`: a SOCKS4 CONNECT to the IPv4 `endpoint` with `user.name` as
/// the USERID.
// Java: java/net/SocksSocketImpl.java:169 SocksSocketImpl.connectV4 (JDK 25.0.1)
fn socks_connect_v4(
    state: &JvmNetState,
    sock: &mut TcpStream,
    endpoint: std::net::SocketAddr,
    deadline: Option<std::time::Instant>,
) -> Result<(), IoException> {
    let std::net::SocketAddr::V4(endpoint) = endpoint else {
        return Err(socket_exception("SOCKS V4 requires IPv4 only addresses"));
    };
    let mut out = vec![SOCKS_PROTO_VERS4, SOCKS_CONNECT];
    out.extend_from_slice(&endpoint.port().to_be_bytes());
    out.extend_from_slice(&endpoint.ip().octets());
    out.extend_from_slice(&socks_latin1(&state.user_name_property()));
    out.push(0);
    socks_write(sock, &out)?;
    let mut data = [0u8; 8];
    let n = read_socks_reply(sock, &mut data, deadline)?;
    if n != 8 {
        return Err(socket_exception(&format!(
            "Reply from SOCKS server has bad length: {n}"
        )));
    }
    if data[0] != 0 && data[0] != 4 {
        return Err(socket_exception("Reply from SOCKS server has bad version"));
    }
    let ex = match data[1] {
        // CD 90: request granted (SOCKS 4).
        90 => None,
        91 => Some("SOCKS request rejected"),
        92 => Some("SOCKS server couldn't reach destination"),
        93 => Some("SOCKS authentication failed"),
        _ => Some("Reply from SOCKS server contains bad status"),
    };
    if let Some(message) = ex {
        let _ = sock.shutdown(std::net::Shutdown::Both);
        return Err(socket_exception(message));
    }
    Ok(())
}

/// Connects to `host:port` through the SOCKS proxy of `proxy` (`new Socket(proxy)`, then
/// `connect(new InetSocketAddress(host, port), connectTimeout)`): SOCKS5 with the methods "no
/// authentication" and "username/password", or SOCKS4 when `socksProxyVersion` is 4 or the
/// server does not answer as a SOCKS5 server. The target is resolved here, as
/// `InetSocketAddress` does, and sent as an address; a name that does not resolve is sent as a
/// name (SOCKS5) or ends in an `UnknownHostException` (SOCKS4). Bazel's `socks://`, `socks4://`
/// and `socks5://` all give a plain `Proxy.Type.SOCKS` (ProxyHelper.java:266), so the scheme
/// does not choose the version.
// Java: java/net/SocksSocketImpl.java:231 SocksSocketImpl.connect (JDK 25.0.1)
// Java: sun/net/NetworkClient.java:161 NetworkClient.doConnect (JDK 25.0.1)
fn connect_socks(
    state: &JvmNetState,
    proxy: &ProxyInfo,
    host: &str,
    port: u16,
    connect_timeout_ms: i32,
    read_timeout_ms: i32,
) -> Result<TcpStream, IoException> {
    // `new InetSocketAddress(host, port)`: `InetAddress.getByName(host)`, IPv4 first; an
    // unresolved address when the name does not resolve.
    let host = connect_host(host);
    let endpoint = if state.is_unresolvable_host(host) {
        None
    } else {
        (host, port).to_socket_addrs().ok().and_then(|addrs| {
            let addrs: Vec<_> = addrs.collect();
            addrs
                .iter()
                .find(|a| a.is_ipv4())
                .or_else(|| addrs.first())
                .copied()
        })
    };
    let deadline = (connect_timeout_ms > 0)
        .then(|| std::time::Instant::now() + Duration::from_millis(connect_timeout_ms as u64));

    // The socket was made with the proxy (`server != null`): connect to the SOCKS server, any
    // failure a SocketException with its message.
    let (proxy_host, proxy_port) = proxy_address(proxy)?;
    let remaining_ms = match socks_remaining(deadline)? {
        None => 0,
        Some(d) => d.as_millis().min(i32::MAX as u128) as i32,
    };
    let mut sock =
        connect_tcp(proxy_host, proxy_port, remaining_ms, read_timeout_ms).map_err(|e| {
            IoException {
                kind: IoExceptionKind::SocketException,
                ..e
            }
        })?;

    let use_v4 = state.socks_proxy_version() == 4;
    let result = (|| {
        if use_v4 {
            // A SOCKS4 request carries an IPv4 address only, so a name that did not resolve
            // cannot be sent. The same exception as the fallback below, whose text is recorded.
            let Some(endpoint) = endpoint else {
                return Err(socks_unknown_host());
            };
            return socks_connect_v4(state, &mut sock, endpoint, deadline);
        }

        // The SOCKS5 greeting (RFC 1928 section 3): two methods, none and username/password.
        socks_write(
            &mut sock,
            &[SOCKS_PROTO_VERS, 2, SOCKS_NO_AUTH, SOCKS_USER_PASSW],
        )?;
        let mut data = [0u8; 2];
        let i = read_socks_reply(&mut sock, &mut data, deadline)?;
        if i != 2 || data[0] != SOCKS_PROTO_VERS {
            // Not a SOCKS5 answer: the JDK falls back to a SOCKS4 request on the same socket.
            let Some(endpoint) = endpoint else {
                return Err(socks_unknown_host());
            };
            return socks_connect_v4(state, &mut sock, endpoint, deadline);
        }
        if data[1] == SOCKS_NO_METHODS {
            return Err(socket_exception("SOCKS : No acceptable methods"));
        }
        if !socks_authenticate(state, data[1], &mut sock, deadline)? {
            return Err(socket_exception("SOCKS : authentication failed"));
        }
        let mut out = vec![SOCKS_PROTO_VERS, SOCKS_CONNECT, 0];
        // ATYP by the endpoint (RFC 1928 section 4): IPv4, IPv6, or a name that did not resolve.
        match endpoint {
            // The name as given: its length in UTF-16 units, low byte only, then its
            // ISO-8859-1 bytes and the port (recorded in tests/data/proxy/http-socks5-domain).
            // Java: java/net/SocksSocketImpl.java:367 SocksSocketImpl.connect (JDK 25.0.1)
            None => {
                out.push(SOCKS_DOMAIN_NAME);
                out.push((host.encode_utf16().count() & 0xff) as u8);
                out.extend_from_slice(&socks_latin1(host));
                out.extend_from_slice(&port.to_be_bytes());
            }
            Some(std::net::SocketAddr::V6(a)) => {
                out.push(SOCKS_IPV6);
                out.extend_from_slice(&a.ip().octets());
                out.extend_from_slice(&a.port().to_be_bytes());
            }
            Some(std::net::SocketAddr::V4(a)) => {
                out.push(SOCKS_IPV4);
                out.extend_from_slice(&a.ip().octets());
                out.extend_from_slice(&a.port().to_be_bytes());
            }
        }
        socks_write(&mut sock, &out)?;
        let mut data = [0u8; 4];
        let i = read_socks_reply(&mut sock, &mut data, deadline)?;
        if i != 4 {
            return Err(socket_exception("Reply from SOCKS server has bad length"));
        }
        let badly_formatted = || socket_exception("Reply from SOCKS server badly formatted");
        let ex = match data[1] {
            // REP 00 (RFC 1928 section 6): then BND.ADDR and BND.PORT, read and dropped.
            SOCKS_REQUEST_OK => match data[3] {
                SOCKS_IPV4 => {
                    let mut addr = [0u8; 4];
                    if read_socks_reply(&mut sock, &mut addr, deadline)? != 4 {
                        return Err(badly_formatted());
                    }
                    let mut port = [0u8; 2];
                    if read_socks_reply(&mut sock, &mut port, deadline)? != 2 {
                        return Err(badly_formatted());
                    }
                    None
                }
                SOCKS_DOMAIN_NAME => {
                    let mut len_byte = [0u8; 1];
                    if read_socks_reply(&mut sock, &mut len_byte, deadline)? != 1 {
                        return Err(badly_formatted());
                    }
                    let len = len_byte[0] as usize;
                    let mut host = vec![0u8; len];
                    if read_socks_reply(&mut sock, &mut host, deadline)? != len {
                        return Err(badly_formatted());
                    }
                    let mut port = [0u8; 2];
                    if read_socks_reply(&mut sock, &mut port, deadline)? != 2 {
                        return Err(badly_formatted());
                    }
                    None
                }
                SOCKS_IPV6 => {
                    let mut addr = [0u8; 16];
                    if read_socks_reply(&mut sock, &mut addr, deadline)? != 16 {
                        return Err(badly_formatted());
                    }
                    let mut port = [0u8; 2];
                    if read_socks_reply(&mut sock, &mut port, deadline)? != 2 {
                        return Err(badly_formatted());
                    }
                    None
                }
                _ => Some("Reply from SOCKS server contains wrong code"),
            },
            SOCKS_GENERAL_FAILURE => Some("SOCKS server general failure"),
            SOCKS_NOT_ALLOWED => Some("SOCKS: Connection not allowed by ruleset"),
            SOCKS_NET_UNREACHABLE => Some("SOCKS: Network unreachable"),
            SOCKS_HOST_UNREACHABLE => Some("SOCKS: Host unreachable"),
            SOCKS_CONN_REFUSED => Some("SOCKS: Connection refused"),
            SOCKS_TTL_EXPIRED => Some("SOCKS: TTL expired"),
            SOCKS_CMD_NOT_SUPPORTED => Some("SOCKS: Command not supported"),
            SOCKS_ADDR_TYPE_NOT_SUP => Some("SOCKS: address type not supported"),
            // Any other reply code is taken as a success.
            _ => None,
        };
        if let Some(message) = ex {
            let _ = sock.shutdown(std::net::Shutdown::Both);
            return Err(socket_exception(message));
        }
        Ok(())
    })();
    result?;
    // The read timeout of the connection (NetworkClient.doConnect sets it after the connect).
    sock.set_read_timeout(Some(timeout(read_timeout_ms)))
        .map_err(|e| map_io_error(&e, true))?;
    Ok(sock)
}

/// Opens a tunnel to `host:port` through an HTTP proxy (`CONNECT`).
///
/// No credentials go with the first `CONNECT` unless an earlier answer to this proxy succeeded
/// (the JDK's authentication cache). A 407 is answered, on a new connection, with what
/// [`JvmNetState::get_http_proxy_authentication`] gives for a tunnel; when it gives nothing, or
/// after `MAX_REDIRECTS` answers, the tunnel fails with the proxy's status line. The type 3
/// message of an NTLM exchange goes on the connection of its type 1. Recorded with the oracle:
/// `tests/data/proxy/https-*`.
// Java: sun/net/www/protocol/http/HttpURLConnection.java:1856 HttpURLConnection.doTunneling0 (JDK 25.0.1)
#[allow(clippy::too_many_arguments)]
fn connect_tunnel(
    state: &JvmNetState,
    proxy: &ProxyInfo,
    host: &str,
    port: u16,
    url_port: i32,
    connect_timeout_ms: i32,
    read_timeout_ms: i32,
) -> Result<TcpStream, IoException> {
    let (proxy_host, proxy_port) = proxy_address(proxy)?;
    // `connectRequestURI(url)` and `HTTP_CONNECT`: what a Digest answer is computed for.
    let connect_request_uri = format!("{host}:{port}");
    let mut proxy_authentication: Option<AuthenticationInfo> = None;
    let mut status_line: String;
    let mut retry_tunnel = 0;
    let mut ntlm = NtlmExchange::default();
    // The connection kept for the next request (`reset()`), if any.
    let mut reuse: Option<TcpStream> = None;
    loop {
        let stream = match reuse.take() {
            Some(stream) => stream,
            None => connect_tcp(proxy_host, proxy_port, connect_timeout_ms, read_timeout_ms)?,
        };
        // sendCONNECTRequest: the request line, then `setIfNotSet` of User-Agent, Host (with
        // the port only when it is not the scheme's default), Accept and Proxy-Connection, then
        // the proxy authentication: the answer to the last 407, else the cached one
        // (setPreemptiveProxyAuthentication).
        let mut request = format!(
            "CONNECT {host}:{port} HTTP/1.1\r\n\
             User-Agent: {JDK_USER_AGENT}\r\n\
             Host: {}\r\n\
             Accept: */*\r\n\
             Proxy-Connection: keep-alive\r\n",
            host_header(host, url_port, 443)
        );
        let authorization = match &proxy_authentication {
            Some(a) => Some(a.clone()),
            None => state.preemptive_proxy_authentication(
                proxy_host,
                proxy.port,
                &connect_request_uri,
                "CONNECT",
            ),
        };
        if let Some(a) = &authorization {
            request.push_str(&format!("{PROXY_AUTHORIZATION}: {}\r\n", a.header_value()));
        }
        request.push_str("\r\n");
        // The JDK writes requests through a `PrintStream` with the default charset (ISO-8859-1).
        (&stream)
            .write_all(&latin1_encode_lossy(&request))
            .map_err(|e| map_io_error(&e, false))?;
        // A buffer of one byte: nothing of the tunnelled stream is consumed with the head.
        let mut reader = BufReader::with_capacity(1, &stream);
        let head = read_response_head(&mut reader)?;
        status_line = head.status_line.clone();
        if head.code == 407 {
            let challenges = filter_ntlm_responses(head.header_values("proxy-authenticate"));
            ntlm.failed_negotiate_check(&challenges, &mut proxy_authentication);
            if !ntlm.second_stage {
                proxy_authentication = state
                    .reset_proxy_authentication(
                        proxy_authentication.as_ref(),
                        &challenges,
                        proxy_host,
                        proxy.port,
                        true,
                        &connect_request_uri,
                        "CONNECT",
                    )
                    .map_err(|e| match e {
                        AuthError::Io(e) => e,
                        AuthError::Unchecked(u) => unchecked_in_connect(u),
                    })?;
                if let Some(a) = &proxy_authentication {
                    ntlm.second_stage = a.is_ntlm();
                    retry_tunnel += 1;
                    // The next try goes on a new connection; this one is dropped.
                    if retry_tunnel < MAX_REDIRECTS {
                        continue;
                    }
                    break;
                }
            } else {
                let kept = drain_for_reuse(reader, &head).is_some();
                if kept {
                    reuse = Some(stream);
                }
                let a = proxy_authentication
                    .as_ref()
                    .expect("the NTLM second stage follows an NTLM answer");
                proxy_authentication =
                    match state.ntlm_second_stage(a, challenges.first().map(String::as_str)) {
                        Ok(Some(a)) => Some(a),
                        Ok(None) => return Err(IoException::new("Authentication failure")),
                        Err(u) => return Err(unchecked_in_connect(u)),
                    };
                ntlm.second_stage = false;
                if retry_tunnel < MAX_REDIRECTS {
                    continue;
                }
                break;
            }
        }
        // The answer that got through goes to the authentication cache.
        if let Some(a) = &proxy_authentication {
            state.add_to_cache(a);
        }
        if head.code == 200 {
            return Ok(stream);
        }
        break;
    }
    Err(IoException::new(format!(
        "Unable to tunnel through proxy. Proxy returns \"{status_line}\""
    )))
}

/// The state of an HTTP connection object that the NTLM exchange uses across its requests.
#[derive(Default)]
struct NtlmExchange {
    /// `doingNTLMp2ndStage`: the last 407 was answered with an NTLM type 1 message (or a
    /// Negotiate/Kerberos token, which Blaze never sends), so the next 407 carries the
    /// proxy's challenge for the same connection.
    second_stage: bool,
    /// `inNegotiateProxy`: a 407 of this exchange offered bare `Negotiate` or `Kerberos`.
    in_negotiate_proxy: bool,
}

impl NtlmExchange {
    /// The "Failed Negotiate" check of each 407: the first bare `Negotiate` or `Kerberos` value
    /// marks the exchange; one in a later 407 means an exchange failed, and the answer in hand
    /// and the NTLM second stage are dropped so that the challenges are answered anew. (The
    /// check also stops Negotiate from being chosen again, which Blaze never chooses.)
    // Java: sun/net/www/protocol/http/HttpURLConnection.java:1433 HttpURLConnection.getInputStream0 (JDK 25.0.1)
    // Java: sun/net/www/protocol/http/HttpURLConnection.java:1905 HttpURLConnection.doTunneling0 (JDK 25.0.1)
    fn failed_negotiate_check(
        &mut self,
        challenges: &[String],
        proxy_authentication: &mut Option<AuthenticationInfo>,
    ) {
        let negotiate = challenges.iter().any(|v| {
            let v = v.trim();
            v.eq_ignore_ascii_case("Negotiate") || v.eq_ignore_ascii_case("Kerberos")
        });
        if negotiate {
            if !self.in_negotiate_proxy {
                self.in_negotiate_proxy = true;
            } else {
                self.second_stage = false;
                *proxy_authentication = None;
            }
        }
    }
}

/// `reset()` before the next request of an NTLM exchange on the same connection: the rest of
/// the 407's body is read (a chunked body or `Content-Length` bytes; nothing without either),
/// and the connection is kept for the next request, or `None` (closed) when that read fails.
// Java: sun/net/www/protocol/http/HttpURLConnection.java:2625 HttpURLConnection.reset (JDK 25.0.1)
fn drain_for_reuse<R: Read + Send>(
    reader: BufReader<R>,
    head: &ResponseHead,
) -> Option<BufReader<R>> {
    let framing = body_framing(head);
    if !matches!(framing, BodyFraming::Fixed(_) | BodyFraming::Chunked(_)) {
        return Some(reader);
    }
    let mut body = BodyStream::new(reader, framing);
    let mut buf = [0u8; 128];
    loop {
        match body.read(&mut buf) {
            Ok(0) => return body.into_reader(),
            Ok(_) => {}
            Err(_) => return None,
        }
    }
}

/// The last line of defence for what is written into the request head: `HttpConnector` applies
/// the JDK's `checkMessageHeader` to caller headers (`RequestProperties`), and the transport
/// applies it again to everything it is given, so that no header can end the header block or
/// start another line.
///
/// PORT: stricter than the JDK in two points, both outside what `HttpConnector` can pass on:
/// a carriage return in a name and a carriage return not followed by a line feed in a value are
/// refused (the JDK writes them as they are; some servers take a bare CR for a line end).
fn check_request_header(name: &str, value: &str) -> Result<(), IoException> {
    let illegal = |message: String| {
        Err(IoException::of(
            IoExceptionKind::UnrecoverableHttpException,
            message,
        ))
    };
    if let Err(e) = super::http_connector::check_message_header(name, value) {
        return illegal(e.0);
    }
    if name.is_empty() || name.contains('\r') {
        return illegal(format!(
            "Illegal character(s) in message header field: {name}"
        ));
    }
    let bytes = value.as_bytes();
    if bytes
        .iter()
        .enumerate()
        .any(|(i, b)| *b == b'\r' && bytes.get(i + 1) != Some(&b'\n'))
    {
        return illegal(format!(
            "Illegal character(s) in message header value: {value}"
        ));
    }
    Ok(())
}

/// The request head: the request line, the caller's headers in their order, then what
/// `HttpURLConnection.writeRequests` adds when the caller has not set it (`setIfNotSet`): `Host`,
/// `Accept` and `Connection: keep-alive` (`Proxy-Connection` through a proxy without a tunnel).
///
/// `Host` always comes from the URL: `HttpURLConnection` does not let a caller set it
/// (`isRestrictedHeader`), and a transport that sent a caller's `Host` would let a request reach
/// another virtual host than the one its URL names. A `Host` among `headers` is an error here.
///
/// `proxy_authorization` is the JDK's own answer to the proxy (after a 407, or cached):
/// `MessageHeader.set` puts it in place of the value of the caller's last `Proxy-Authorization`
/// (recorded: `tests/data/proxy/http-enc-raw-407`); when the caller set none, `set` appends a
/// `Proxy-authorization` where [`JdkProxyAuthorization`] says.
// Java: sun/net/www/protocol/http/HttpURLConnection.java HttpURLConnection.writeRequests (JDK 25.0.2)
fn request_head(
    url: &JavaUri,
    host: &str,
    default_port: u16,
    headers: &[(String, String)],
    through_proxy_without_tunnel: bool,
    proxy_authorization: Option<(&str, JdkProxyAuthorization)>,
) -> Result<String, IoException> {
    let has = |name: &str| headers.iter().any(|(k, _)| k.eq_ignore_ascii_case(name));
    if has("host") {
        return Err(IoException::of(
            IoExceptionKind::UnrecoverableHttpException,
            "the Host header is set from the URL and cannot be overridden",
        ));
    }
    let mut request = format!(
        "GET {} HTTP/1.1\r\n",
        request_target(url, through_proxy_without_tunnel)
    );
    // `requests.set("Proxy-authorization", value)`: the caller's headers are in `requests`
    // (`setRequestProperty`), so the last of them with that name gets the value; without one the
    // key is added at the end of what `requests` holds at that moment.
    // Java: sun/net/www/MessageHeader.java:457 MessageHeader.set (JDK 25.0.1)
    let caller_index = headers
        .iter()
        .rposition(|(k, _)| k.eq_ignore_ascii_case("Proxy-Authorization"));
    let (replaced, appended) = match (proxy_authorization, caller_index) {
        (Some((value, _)), Some(i)) => (Some((i, value)), None),
        (Some((value, position)), None) => (None, Some((value, position))),
        (None, _) => (None, None),
    };
    let append = |request: &mut String, at: JdkProxyAuthorization| {
        if let Some((value, position)) = appended
            && position == at
        {
            request.push_str(&format!("{PROXY_AUTHORIZATION}: {value}\r\n"));
        }
    };
    for (i, (name, value)) in headers.iter().enumerate() {
        check_request_header(name, value)?;
        let value = match replaced {
            Some((j, v)) if j == i => v,
            _ => value.as_str(),
        };
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    append(&mut request, JdkProxyAuthorization::AfterCallerHeaders);
    request.push_str(&format!(
        "Host: {}\r\n",
        host_header(host, url.get_port(), default_port)
    ));
    if !has("accept") {
        request.push_str("Accept: */*\r\n");
    }
    // The connection is not reused: it is dropped with the body stream.
    if through_proxy_without_tunnel {
        if !has("proxy-connection") {
            request.push_str("Proxy-Connection: keep-alive\r\n");
        }
    } else if !has("connection") {
        request.push_str("Connection: keep-alive\r\n");
    }
    append(&mut request, JdkProxyAuthorization::Last);
    request.push_str("\r\n");
    Ok(request)
}

/// Where the JDK's own `Proxy-authorization` stands in a request through the proxy when the
/// caller set no `Proxy-Authorization` (`MessageHeader.set` appends a key it does not find, and
/// later `set`s change only its value). Recorded with the oracle, an https download through
/// `HTTPS_PROXY=http://user:pass@...` falling back to an http mirror through
/// `HTTP_PROXY=http://...` on the same proxy (`tests/data/proxy/mirror-*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum JdkProxyAuthorization {
    /// Set by `setPreemptiveProxyAuthentication` (an answer cached for the proxy) at the start
    /// of the connection object's first `writeRequests`, before the request line, `Host`,
    /// `Accept` and `Proxy-Connection` are added: right after the caller's headers.
    // Java: sun/net/www/protocol/http/HttpURLConnection.java:597 HttpURLConnection.writeRequests (JDK 25.0.1)
    AfterCallerHeaders,
    /// Set after a 407 (`AuthenticationInfo.setHeaders` through `setAuthenticationProperty`)
    /// into the request head the first `writeRequests` completed: last.
    // Java: sun/net/www/protocol/http/HttpURLConnection.java:2212 HttpURLConnection.getHttpProxyAuthentication (JDK 25.0.1)
    // Java: sun/net/www/protocol/http/HttpURLConnection.java:3006 HttpURLConnection.setAuthenticationProperty (JDK 25.0.1)
    Last,
}

/// How the body of a response is framed.
// Java: sun/net/www/http/HttpClient.java HttpClient.parseHTTPHeader (JDK 25.0.2)
pub fn body_framing(head: &ResponseHead) -> BodyFraming {
    if head.code == 204 || head.code == 304 {
        return BodyFraming::Empty;
    }
    // "Transfer-Encoding: chunked" decides, whatever the HTTP version of the response.
    if head
        .header("transfer-encoding")
        .is_some_and(|te| te.eq_ignore_ascii_case("chunked"))
    {
        return BodyFraming::Chunked(ChunkState::AwaitingChunkHeader);
    }
    match head
        .header("content-length")
        .and_then(|l| l.trim().parse::<u64>().ok())
    {
        Some(0) => BodyFraming::Empty,
        Some(len) => BodyFraming::Fixed(len),
        None => BodyFraming::UntilClose,
    }
}

/// Opens the connection, sends the request and reads the response head, in the JVM `state`.
/// `tls` replaces the default TLS configuration (tests only).
///
/// Through an HTTP proxy without a tunnel, a 407 is answered on a new connection with what
/// [`JvmNetState::get_http_proxy_authentication`] gives, up to `MAX_REDIRECTS` requests; when it
/// gives nothing (or at the limit) the 407 is the response. Recorded with the oracle:
/// `tests/data/proxy/http-*`.
// Java: sun/net/www/protocol/http/HttpURLConnection.java HttpURLConnection.getInputStream0 (JDK 25.0.2)
fn open_connection(
    state: &JvmNetState,
    url: &JavaUri,
    proxy: &ProxyInfo,
    headers: &[(String, String)],
    connect_timeout_ms: i32,
    read_timeout_ms: i32,
    tls: Option<Arc<ClientConfig>>,
) -> Result<UrlConnection, IoException> {
    let https = match url.get_scheme().map(str::to_ascii_lowercase).as_deref() {
        Some("http") => false,
        Some("https") => true,
        other => {
            return Err(IoException::of(
                IoExceptionKind::UnrecoverableHttpException,
                format!("unknown protocol: {}", other.unwrap_or("")),
            ));
        }
    };
    // `URL.openConnection` makes an `HttpURLConnection`: its class is initialised by the first.
    state.http_url_connection_class_init();
    let host = url.get_host().ok_or_else(|| {
        IoException::of(
            IoExceptionKind::UnrecoverableHttpException,
            format!("no host in URL: {}", url.as_str()),
        )
    })?;
    let default_port: u16 = if https { 443 } else { 80 };
    let port: u16 = match url.get_port() {
        p if p < 0 => default_port,
        p => u16::try_from(p).map_err(|_| {
            IoException::of(
                IoExceptionKind::UnrecoverableHttpException,
                format!("port out of range: {p}"),
            )
        })?,
    };
    // Built before anything is connected: a bad header fails without a request.
    let through_proxy_without_tunnel = proxy.proxy_type == ProxyType::HTTP && !https;
    request_head(
        url,
        host,
        default_port,
        headers,
        through_proxy_without_tunnel,
        None,
    )?;

    if !through_proxy_without_tunnel {
        let tcp = match proxy.proxy_type {
            ProxyType::DIRECT => connect_tcp(host, port, connect_timeout_ms, read_timeout_ms)?,
            ProxyType::HTTP => connect_tunnel(
                state,
                proxy,
                host,
                port,
                url.get_port(),
                connect_timeout_ms,
                read_timeout_ms,
            )?,
            ProxyType::SOCKS => connect_socks(
                state,
                proxy,
                host,
                port,
                connect_timeout_ms,
                read_timeout_ms,
            )?,
        };
        let request = request_head(url, host, default_port, headers, false, None)?;
        let (reader, head) = send_request(host, https, tcp, &request, tls)?;
        return Ok(url_connection(url, reader, head));
    }

    // Through the proxy without a tunnel: the absolute-form request goes to the proxy, with the
    // `Proxy-Authorization` that `HttpConnector` set as a request property, until the JDK has an
    // answer of its own (after a 407, or cached from an earlier one to this proxy).
    let (proxy_host, proxy_port) = proxy_address(proxy)?;
    // `getRequestURI()` (the absolute form through the proxy) and the method: what a Digest
    // answer is computed for.
    let request_uri = request_target(url, true);
    let mut proxy_authentication: Option<AuthenticationInfo> = None;
    // Where the JDK's own header went in this connection object's request head, once it has one.
    let mut jdk_header_position: Option<JdkProxyAuthorization> = None;
    let mut requests = 0;
    let mut redirects = 0;
    let mut ntlm = NtlmExchange::default();
    // The connection kept for the next request (`reset()`), if any.
    let mut reuse: Option<BufReader<Connection>> = None;
    loop {
        requests += 1;
        let authorization = match &proxy_authentication {
            Some(a) => Some(a.clone()),
            None => {
                state.preemptive_proxy_authentication(proxy_host, proxy.port, &request_uri, "GET")
            }
        };
        if authorization.is_some() && jdk_header_position.is_none() {
            jdk_header_position = Some(if requests == 1 {
                JdkProxyAuthorization::AfterCallerHeaders
            } else {
                JdkProxyAuthorization::Last
            });
        }
        let request = request_head(
            url,
            host,
            default_port,
            headers,
            true,
            authorization
                .as_ref()
                .map(|a| (a.header_value(), jdk_header_position.unwrap())),
        )?;
        let (reader, head) = match reuse.take() {
            Some(reader) => send_on(reader, &request)?,
            None => {
                let tcp = connect_tcp(proxy_host, proxy_port, connect_timeout_ms, read_timeout_ms)?;
                send_request(host, false, tcp, &request, None)?
            }
        };
        if head.code == 407 {
            let challenges = filter_ntlm_responses(head.header_values("proxy-authenticate"));
            ntlm.failed_negotiate_check(&challenges, &mut proxy_authentication);
            if !ntlm.second_stage {
                proxy_authentication = match state.reset_proxy_authentication(
                    proxy_authentication.as_ref(),
                    &challenges,
                    proxy_host,
                    proxy.port,
                    false,
                    &request_uri,
                    "GET",
                ) {
                    Ok(a) => a,
                    // PORT: the IOException leaves getInputStream0 with this 407 parsed, and
                    // `getResponseCode` (which HttpConnector calls first) gives its status: the
                    // 407 is the response, as when no answer is found.
                    // Java: java/net/HttpURLConnection.java HttpURLConnection.getResponseCode (JDK 25.0.1)
                    Err(AuthError::Io(_)) => return Ok(url_connection(url, reader, head)),
                    Err(AuthError::Unchecked(u)) => unchecked_in_get_response_code(u),
                };
                if let Some(a) = &proxy_authentication {
                    ntlm.second_stage = a.is_ntlm();
                    redirects += 1;
                    // The next try goes on a new connection; this one is dropped. At the limit
                    // the JDK throws "Server redirected too many times", and `getResponseCode`
                    // gives the status of this 407.
                    if redirects < MAX_REDIRECTS {
                        continue;
                    }
                }
            } else {
                // The type 3 message goes on this connection (`reset()`); `responses` is
                // emptied, so a failure here leaves no status: the IOException is the result.
                reuse = drain_for_reuse(reader, &head);
                let a = proxy_authentication
                    .as_ref()
                    .expect("the NTLM second stage follows an NTLM answer");
                proxy_authentication =
                    match state.ntlm_second_stage(a, challenges.first().map(String::as_str)) {
                        Ok(Some(a)) => Some(a),
                        Ok(None) => return Err(IoException::new("Authentication failure")),
                        Err(u) => unchecked_in_get_response_code(u),
                    };
                ntlm.second_stage = false;
                // `redirects` is below the limit: it grows only on the way into this stage.
                continue;
            }
        } else if let Some(a) = &proxy_authentication {
            // The answer that got through goes to the authentication cache.
            state.add_to_cache(a);
        }
        return Ok(url_connection(url, reader, head));
    }
}

/// Wraps `tcp` in TLS when `https`, sends `request` and reads the final response head.
fn send_request(
    host: &str,
    https: bool,
    tcp: TcpStream,
    request: &str,
    tls: Option<Arc<ClientConfig>>,
) -> Result<(BufReader<Connection>, ResponseHead), IoException> {
    let connection = if https {
        let config = match tls {
            Some(config) => config,
            None => tls_config()?,
        };
        let server_name = ServerName::try_from(connect_host(host).to_string())
            .map_err(|e| IoException::of(IoExceptionKind::SSLException, e.to_string()))?;
        let client = ClientConnection::new(config, server_name)
            .map_err(|e| IoException::of(IoExceptionKind::SSLException, e.to_string()))?;
        Connection::Tls(Box::new(StreamOwned::new(client, tcp)))
    } else {
        Connection::Plain(tcp)
    };
    send_on(BufReader::new(connection), request)
}

/// Flushes `out`, again each time the flush fails with an interrupted system call (an error of
/// kind `Interrupted` that carries an OS error code); any other error is returned at once.
///
/// PORT: Blaze-only. The JDK's socket write goes round again while its status is the one the
/// JDK names `INTERRUPTED` (`sun.nio.ch.NioSocketImpl.implWrite` with
/// `sun.nio.ch.IOStatus.okayToRetry`, JDK 25.0.2, as javap of the oracle's embedded JDK shows);
/// this function does the same for an interrupted system call. The call sites that flush a TLS
/// stream whose socket has a send timeout retry through here: `send_on` here, and blaze_remote's
/// `write_all_flush` (HTTP cache client) and `send_http_request` (credentials).
pub fn flush_retrying_interrupted_system_calls(out: &mut (impl Write + ?Sized)) -> io::Result<()> {
    loop {
        match out.flush() {
            Err(e) if e.kind() == io::ErrorKind::Interrupted && e.raw_os_error().is_some() => {}
            result => return result,
        }
    }
}

/// Sends `request` on the connection of `reader` and reads the final response head.
fn send_on(
    mut reader: BufReader<Connection>,
    request: &str,
) -> Result<(BufReader<Connection>, ResponseHead), IoException> {
    // sun.net.www.http.HttpClient writes the request through a `PrintStream` with
    // `NetworkClient.encoding`, the default charset (ISO-8859-1): header values are internal
    // strings and leave as their bytes.
    let connection = reader.get_mut();
    // The socket has a send timeout (`connect_tcp`); this call site retries a flush that fails
    // with an interrupted system call.
    connection
        .write_all(&latin1_encode_lossy(request))
        .and_then(|()| flush_retrying_interrupted_system_calls(connection))
        .map_err(|e| map_io_error(&e, false))?;

    let head = loop {
        let head = read_response_head(&mut reader)?;
        if head.code == 101 {
            // HttpClient.parseHTTPHeader: a ProtocolException.
            return Err(IoException::new("Unexpected 101 response from server"));
        }
        // "Ignoring interim informational 1xx response": the final response follows.
        if !(100..200).contains(&head.code) {
            break head;
        }
    };
    Ok((reader, head))
}

fn url_connection(
    url: &JavaUri,
    reader: BufReader<Connection>,
    head: ResponseHead,
) -> UrlConnection {
    let framing = body_framing(&head);
    UrlConnection::new(
        url.clone(),
        head.code,
        Some(head.message),
        head.headers,
        Ok(Box::new(BodyStream::new(reader, framing))),
    )
}

/// [`HttpTransport::open`] in the JVM `state` (tests that need a fresh JVM).
pub fn open_in(
    state: &JvmNetState,
    url: &JavaUri,
    proxy: &ProxyInfo,
    headers: &[(String, String)],
    connect_timeout_ms: i32,
    read_timeout_ms: i32,
) -> Result<UrlConnection, IoException> {
    open_connection(
        state,
        url,
        proxy,
        headers,
        connect_timeout_ms,
        read_timeout_ms,
        None,
    )
}

impl HttpTransport for SocketTransport {
    fn open(
        &self,
        url: &JavaUri,
        proxy: &ProxyInfo,
        headers: &[(String, String)],
        connect_timeout_ms: i32,
        read_timeout_ms: i32,
    ) -> Result<UrlConnection, IoException> {
        open_connection(
            JvmNetState::global(),
            url,
            proxy,
            headers,
            connect_timeout_ms,
            read_timeout_ms,
            None,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A writer whose `flush` fails with the errors of `failures`, in order, then succeeds.
    struct FailingFlush {
        failures: Vec<io::Error>,
        flushes: usize,
    }

    impl Write for FailingFlush {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            self.flushes += 1;
            if self.failures.is_empty() {
                Ok(())
            } else {
                Err(self.failures.remove(0))
            }
        }
    }

    /// Blaze-only. The JDK's socket write goes round again while its status is the one the JDK
    /// names `INTERRUPTED` (`sun.nio.ch.NioSocketImpl.implWrite` with
    /// `sun.nio.ch.IOStatus.okayToRetry`, JDK 25.0.2); the function does the same for an
    /// interrupted system call. An error of kind `Interrupted` without an OS error code (a
    /// port-made interruption) is not retried.
    #[test]
    fn blaze_only_flush_is_retried_after_a_raw_eintr() {
        let mut out = FailingFlush {
            failures: vec![io::Error::from_raw_os_error(libc::EINTR)],
            flushes: 0,
        };
        flush_retrying_interrupted_system_calls(&mut out).unwrap();
        assert_eq!(out.flushes, 2);

        let mut out = FailingFlush {
            failures: vec![io::Error::new(io::ErrorKind::Interrupted, "interrupted")],
            flushes: 0,
        };
        let e = flush_retrying_interrupted_system_calls(&mut out).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::Interrupted);
        assert_eq!(e.raw_os_error(), None);
        assert_eq!(out.flushes, 1);
    }

    /// Byte-strings review 2026-11-20 S1-4. Expected values from the oracle's JDK (Zulu 25.0.2,
    /// `-Dfile.encoding=ISO-8859-1`): an `HttpURLConnection` through an HTTP proxy, after a 407,
    /// sends `Proxy-authorization: Basic 6Tpwdw==` for the `Authenticator` user `é` (U+00E9,
    /// what `internalToUnicode` makes of C3 A9) and password `pw`. A char above U+00FF is `?`
    /// (`Basic Pzpwdw==` for `中`).
    #[test]
    fn connect_tunnel_credentials_are_latin1_of_the_unicode_string() {
        use blaze_util::string_encoding::latin1_decode;
        let answer = |url: &str| {
            let state = JvmNetState::new();
            super::super::proxy_helper::create_proxy_info_in(
                &state,
                Some(&latin1_decode(url.as_bytes())),
                None,
                None,
            )
            .unwrap();
            state
                .get_http_proxy_authentication(
                    &["Basic realm=\"r\"".into()],
                    "127.0.0.1",
                    3128,
                    true,
                    "origin.example:443",
                    "CONNECT",
                )
                .unwrap()
                .unwrap()
                .header_value()
                .to_string()
        };
        assert_eq!(answer("http://é:pw@127.0.0.1:3128"), "Basic 6Tpwdw==");
        assert_eq!(answer("http://中:pw@127.0.0.1:3128"), "Basic Pzpwdw==");
        assert_eq!(
            answer("http://user:pass@127.0.0.1:3128"),
            "Basic dXNlcjpwYXNz"
        );
    }

    fn read_all(body: &mut BodyStream<&'static [u8]>) -> Result<Vec<u8>, IoException> {
        let mut out = Vec::new();
        let mut buf = [0u8; 5];
        loop {
            let n = body.read(&mut buf)?;
            if n == 0 {
                return Ok(out);
            }
            out.extend_from_slice(&buf[..n]);
        }
    }

    fn chunked(raw: &'static [u8]) -> Result<Vec<u8>, IoException> {
        read_all(&mut BodyStream::chunked(raw))
    }

    #[test]
    fn chunked_body_is_decoded() {
        assert_eq!(
            chunked(b"3\r\nhel\r\nb;ext=1\r\nlo world!!!\r\n0\r\n\r\n").unwrap(),
            b"hello world!!!"
        );
        // Trailer fields are skipped.
        assert_eq!(
            chunked(b"5\r\nhello\r\n0\r\nX-Trailer: 1\r\n\r\n").unwrap(),
            b"hello"
        );
        assert_eq!(chunked(b"0\r\n\r\n").unwrap(), b"");
    }

    /// `ChunkedInputStream`: every way a chunked body can stop early is "Premature EOF".
    #[test]
    fn truncated_chunked_body_is_premature_eof() {
        for raw in [
            // cut off in the middle of a chunk's data
            &b"a\r\nhello"[..],
            // after a chunk's data, before its CRLF
            b"5\r\nhello",
            // after a complete chunk, before the next chunk-size line
            b"5\r\nhello\r\n",
            // inside a chunk-size line
            b"5\r\nhello\r\n1",
            // after the last chunk, before the end of the trailer
            b"5\r\nhello\r\n0\r\n",
            b"5\r\nhello\r\n0\r\nX-Trailer: 1\r\n",
            // nothing at all
            b"",
        ] {
            let e = chunked(raw).unwrap_err();
            assert_eq!(e.kind, IoExceptionKind::IOException, "{raw:?}");
            assert_eq!(e.get_message(), "Premature EOF", "{raw:?}");
        }
    }

    /// `ChunkedInputStream.processRaw`, state by state.
    #[test]
    fn chunk_framing_follows_the_jdk() {
        let message = |raw: &'static [u8]| chunked(raw).unwrap_err().get_message();
        // Chunk header: the leading hex digits up to the LF; a CR is not required, and what
        // follows the digits (an extension, anything) is ignored.
        assert_eq!(chunked(b"5\nhello\r\n0\r\n\r\n").unwrap(), b"hello");
        assert_eq!(chunked(b"5 ; ext\r\nhello\r\n0\r\n\r\n").unwrap(), b"hello");
        assert_eq!(chunked(b"5xyz\r\nhello\r\n0\r\n\r\n").unwrap(), b"hello");
        // Integer.parseInt of no digits, or of more than an int, is a NumberFormatException.
        assert_eq!(message(b"zz\r\nhello\r\n0\r\n\r\n"), "Bogus chunk size");
        assert_eq!(message(b"\r\nhello\r\n0\r\n\r\n"), "Bogus chunk size");
        assert_eq!(message(b" 5\r\nhello\r\n0\r\n\r\n"), "Bogus chunk size");
        assert_eq!(message(b"80000000\r\n"), "Bogus chunk size");
        // After the chunk's data: CR, then LF.
        assert_eq!(message(b"5\r\nhelloXX\r\n0\r\n\r\n"), "missing CR");
        assert_eq!(message(b"5\r\nhello\rX0\r\n\r\n"), "missing LF");
        // Trailer lines end in CR LF and are `key:value`.
        assert_eq!(
            message(b"5\r\nhello\r\n0\r\n\n"),
            "LF should be proceeded by CR"
        );
        assert_eq!(
            message(b"5\r\nhello\r\n0\r\nX-Trailer: 1\n\r\n"),
            "LF should be proceeded by CR"
        );
        assert_eq!(
            message(b"5\r\nhello\r\n0\r\nnot a trailer\r\n\r\n"),
            "Malformed tailer - format should be key:value"
        );
    }

    /// `MAX_CHUNK_HEADER_SIZE`: a chunk header without a line feed in 2050 bytes.
    #[test]
    fn chunk_header_too_long() {
        let raw: &'static [u8] = Box::leak(vec![b'1'; 4000].into_boxed_slice());
        assert_eq!(
            chunked(raw).unwrap_err().get_message(),
            "Chunk header too long"
        );
    }

    /// `MeteredStream`: a body shorter than `Content-Length` ends normally.
    #[test]
    fn short_fixed_length_body_ends_normally() {
        let mut body = BodyStream::new(BufReader::new(&b"short"[..]), BodyFraming::Fixed(10));
        assert_eq!(read_all(&mut body).unwrap(), b"short");
        // And a longer one stops at Content-Length.
        let mut body = BodyStream::new(
            BufReader::new(&b"0123456789tail"[..]),
            BodyFraming::Fixed(10),
        );
        assert_eq!(read_all(&mut body).unwrap(), b"0123456789");
    }

    #[test]
    fn response_head_is_parsed() {
        let mut raw =
            &b"HTTP/1.1 404 Not Found\r\nContent-Type: text/plain\r\nX-A:  b \r\n\r\nbody"[..];
        let head = read_response_head(&mut raw).unwrap();
        assert_eq!(head.code, 404);
        assert_eq!(head.message, "Not Found");
        assert_eq!(
            head.headers,
            vec![
                ("content-type".to_string(), "text/plain".to_string()),
                ("x-a".to_string(), "b".to_string()),
            ]
        );
        assert_eq!(raw, b"body");

        let e = read_response_head(&mut &b""[..]).unwrap_err();
        assert_eq!(e.kind, IoExceptionKind::SocketException);
        assert_eq!(e.get_message(), "Unexpected end of file from server");
    }

    /// Byte-strings review 2026-11-20 S2-6: the status line is Latin-1 text and its parts are
    /// trimmed as Java's `String.trim()` does (chars <= ' '), which keeps U+0085 and U+00A0.
    #[test]
    fn status_line_trim_keeps_latin1_spaces() {
        let mut raw = &b"HTTP/1.1 200 OK\xa0\x85\r\n\r\n"[..];
        let head = read_response_head(&mut raw).unwrap();
        assert_eq!(head.code, 200);
        assert_eq!(head.message, "OK\u{a0}\u{85}");
    }

    #[test]
    fn request_target_and_host() {
        let url = JavaUri::create("http://example.com:8080/a%20b/c?x=1#frag").unwrap();
        assert_eq!(request_target(&url, false), "/a%20b/c?x=1");
        assert_eq!(
            request_target(&url, true),
            "http://example.com:8080/a%20b/c?x=1"
        );
        assert_eq!(host_header("example.com", 8080, 80), "example.com:8080");
        assert_eq!(host_header("example.com", -1, 80), "example.com");
        assert_eq!(host_header("example.com", 443, 443), "example.com");
        let url = JavaUri::create("https://example.com").unwrap();
        assert_eq!(request_target(&url, false), "/");
    }

    // ---------------------------------------------------------------------------------------
    // Response head (review 2026-11-18 round 3, R3-3, R3-5)
    // ---------------------------------------------------------------------------------------

    /// `MessageHeader.mergeHeader`: a continuation line is appended to the previous header with
    /// one space for the line break and its first character.
    #[test]
    fn folded_response_headers_are_merged() {
        let mut raw = &b"HTTP/1.1 200 OK\r\nX-A: one\r\n\ttwo: 2\r\n  three\r\nX-B:\r\n b\r\nno colon\r\nX-C: c \r\n\r\n"[..];
        let head = read_response_head(&mut raw).unwrap();
        assert_eq!(
            head.headers,
            vec![
                ("x-a".to_string(), "one two: 2  three".to_string()),
                ("x-b".to_string(), "b".to_string()),
                ("x-c".to_string(), "c".to_string()),
            ]
        );
    }

    fn head_of(raw: &'static [u8]) -> ResponseHead {
        read_response_head(&mut &raw[..]).unwrap()
    }

    /// `HttpClient.parseHTTPHeader`: chunked wins over `Content-Length`, whatever the version.
    #[test]
    fn body_framing_follows_the_jdk() {
        let chunked = BodyFraming::Chunked(ChunkState::AwaitingChunkHeader);
        assert_eq!(
            body_framing(&head_of(
                b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nTransfer-Encoding: Chunked\r\n\r\n"
            )),
            chunked
        );
        assert_eq!(
            body_framing(&head_of(
                b"HTTP/1.0 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n"
            )),
            chunked
        );
        // Not exactly "chunked": not chunked.
        assert_eq!(
            body_framing(&head_of(
                b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip, chunked\r\nContent-Length: 5\r\n\r\n"
            )),
            BodyFraming::Fixed(5)
        );
        assert_eq!(
            body_framing(&head_of(b"HTTP/1.1 200 OK\r\n\r\n")),
            BodyFraming::UntilClose
        );
        assert_eq!(
            body_framing(&head_of(
                b"HTTP/1.1 304 Not Modified\r\nContent-Length: 5\r\n\r\n"
            )),
            BodyFraming::Empty
        );
    }

    // ---------------------------------------------------------------------------------------
    // Request head (review 2026-11-18 round 3, R3-1, R3-6, R3-9)
    // ---------------------------------------------------------------------------------------

    fn header(name: &str, value: &str) -> (String, String) {
        (name.to_string(), value.to_string())
    }

    /// `HttpURLConnection.writeRequests`: the caller's properties, then Host, Accept and
    /// Connection where not set. Repeated properties are separate lines.
    #[test]
    fn request_head_is_written_as_the_jdk_writes_it() {
        let url = JavaUri::create("http://example.com:8080/a?b=c").unwrap();
        let headers = [
            header("Accept-Encoding", "gzip"),
            header("X-Multi", "1"),
            header("X-Multi", "2"),
            header("User-Agent", "bazel/test"),
        ];
        assert_eq!(
            request_head(&url, "example.com", 80, &headers, false, None).unwrap(),
            "GET /a?b=c HTTP/1.1\r\n\
             Accept-Encoding: gzip\r\n\
             X-Multi: 1\r\n\
             X-Multi: 2\r\n\
             User-Agent: bazel/test\r\n\
             Host: example.com:8080\r\n\
             Accept: */*\r\n\
             Connection: keep-alive\r\n\
             \r\n"
        );
        // Through a proxy without a tunnel: the absolute form and Proxy-Connection. The proxy
        // credentials are a request property set by HttpConnector, written once.
        let headers = [
            header("Proxy-Authorization", "Basic dXNlcjpwYXNz"),
            header("Accept", "text/plain"),
            header("Connection", "close"),
        ];
        assert_eq!(
            request_head(&url, "example.com", 80, &headers, true, None).unwrap(),
            "GET http://example.com:8080/a?b=c HTTP/1.1\r\n\
             Proxy-Authorization: Basic dXNlcjpwYXNz\r\n\
             Accept: text/plain\r\n\
             Connection: close\r\n\
             Host: example.com:8080\r\n\
             Proxy-Connection: keep-alive\r\n\
             \r\n"
        );
    }

    /// The transport's own check of what it writes: nothing can end the header block early,
    /// and `Host` is never taken from the caller.
    #[test]
    fn request_head_refuses_header_injection() {
        let url = JavaUri::create("http://example.com/").unwrap();
        let error = |name: &str, value: &str| {
            let e = request_head(&url, "example.com", 80, &[header(name, value)], false, None)
                .unwrap_err();
            assert_eq!(e.kind, IoExceptionKind::UnrecoverableHttpException);
            e.get_message()
        };
        // The JDK's two messages (checkMessageHeader).
        assert_eq!(
            error("Authorization", "Bearer tok\n"),
            "Illegal character(s) in message header value: Bearer tok\n"
        );
        assert_eq!(
            error("Authorization", "Bearer tok\r\nX-Injected: 1"),
            "Illegal character(s) in message header value: Bearer tok\r\nX-Injected: 1"
        );
        assert_eq!(
            error("X-A\nX-B", "v"),
            "Illegal character(s) in message header field: X-A\nX-B"
        );
        assert_eq!(
            error("X-A: v\r\nX-B", "v"),
            "Illegal character(s) in message header field: X-A: v\r\nX-B"
        );
        // Beyond the JDK: a bare carriage return.
        assert_eq!(
            error("X-A\rX-B", "v"),
            "Illegal character(s) in message header field: X-A\rX-B"
        );
        assert_eq!(
            error("X-A", "v\rX-B: 1"),
            "Illegal character(s) in message header value: v\rX-B: 1"
        );
        assert_eq!(
            error("hOsT", "other.example"),
            "the Host header is set from the URL and cannot be overridden"
        );
        // A continuation line is legal for the JDK and stays inside its header.
        assert!(
            request_head(
                &url,
                "example.com",
                80,
                &[header("X-A", "one\n two")],
                false,
                None
            )
            .unwrap()
            .contains("X-A: one\n two\r\nHost: example.com\r\n")
        );
    }

    // ---------------------------------------------------------------------------------------
    // TLS and proxies, against local servers (review 2026-11-18 round 3, R3-2)
    // ---------------------------------------------------------------------------------------
    //
    // testdata/: a throwaway CA (its private key was deleted after signing) and a certificate
    // for `localhost` signed by it, valid until 2126. The CA is trusted by nothing but the
    // client configuration these tests build.

    use std::net::{Shutdown, TcpListener};
    use std::sync::Mutex;

    use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

    const TEST_CA: &[u8] = include_bytes!("testdata/test_ca.der");
    const TEST_SERVER_CERT: &[u8] = include_bytes!("testdata/test_server.der");
    const TEST_SERVER_KEY: &[u8] = include_bytes!("testdata/test_server_key.pk8");

    /// A client configuration that trusts the test CA only.
    fn test_ca_client_config() -> Arc<ClientConfig> {
        let mut roots = RootCertStore::empty();
        roots.add(CertificateDer::from(TEST_CA.to_vec())).unwrap();
        Arc::new(
            ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_root_certificates(roots)
                .with_no_client_auth(),
        )
    }

    fn read_head(stream: &mut impl Read) -> String {
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            match stream.read(&mut byte) {
                Ok(1) => head.push(byte[0]),
                _ => break,
            }
        }
        String::from_utf8_lossy(&head).into_owned()
    }

    /// An HTTPS server on 127.0.0.1 with the `localhost` certificate: answers every request
    /// with `response`. Returns the port and the request heads received over TLS.
    fn tls_server(response: &'static str) -> (u16, Arc<Mutex<Vec<String>>>) {
        let config = Arc::new(
            rustls::ServerConfig::builder_with_provider(Arc::new(
                rustls::crypto::ring::default_provider(),
            ))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![CertificateDer::from(TEST_SERVER_CERT.to_vec())],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(TEST_SERVER_KEY.to_vec())),
            )
            .unwrap(),
        );
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let recorded = requests.clone();
        std::thread::spawn(move || {
            for socket in listener.incoming() {
                let Ok(socket) = socket else { return };
                let Ok(connection) = rustls::ServerConnection::new(config.clone()) else {
                    continue;
                };
                let mut tls = StreamOwned::new(connection, socket);
                let head = read_head(&mut tls);
                if head.is_empty() {
                    // The handshake failed (the client did not accept the certificate).
                    continue;
                }
                recorded.lock().unwrap().push(head);
                let _ = tls.write_all(response.as_bytes());
                tls.conn.send_close_notify();
                let _ = tls.flush();
                let _ = tls.sock.shutdown(Shutdown::Both);
            }
        });
        (port, requests)
    }

    fn read_body(mut connection: UrlConnection) -> Result<Vec<u8>, IoException> {
        let mut stream = connection.get_input_stream()?;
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

    const OK_CHUNKED: &str =
        "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n6\r\nsecure\r\n0\r\n\r\n";

    fn open_test(
        url: &str,
        proxy: &ProxyInfo,
        headers: &[(String, String)],
        tls: Option<Arc<ClientConfig>>,
    ) -> Result<UrlConnection, IoException> {
        open_connection(
            &JvmNetState::new(),
            &JavaUri::create(url).unwrap(),
            proxy,
            headers,
            5000,
            5000,
            tls,
        )
    }

    #[test]
    fn https_request_to_a_server_with_a_trusted_certificate() {
        let (port, requests) = tls_server(OK_CHUNKED);
        let connection = open_test(
            &format!("https://localhost:{port}/a/b?c=d"),
            &ProxyInfo::no_proxy(),
            &[header("User-Agent", "bazel/test")],
            Some(test_ca_client_config()),
        )
        .unwrap();
        assert_eq!(connection.get_response_code(), 200);
        assert_eq!(read_body(connection).unwrap(), b"secure");
        let requests = requests.lock().unwrap().clone();
        assert_eq!(requests.len(), 1);
        assert!(
            requests[0].starts_with("GET /a/b?c=d HTTP/1.1\r\nUser-Agent: bazel/test\r\n"),
            "{requests:?}"
        );
        assert!(
            requests[0].contains(&format!("\r\nHost: localhost:{port}\r\n")),
            "{requests:?}"
        );
    }

    /// The default configuration (the public CA roots) does not trust the test CA: the
    /// handshake fails with an SSLException that names the certificate, and no request is sent,
    /// neither over TLS nor in the clear.
    #[test]
    fn https_request_to_a_server_with_an_untrusted_certificate_fails() {
        let (port, requests) = tls_server(OK_CHUNKED);
        let e = open_test(
            &format!("https://localhost:{port}/"),
            &ProxyInfo::no_proxy(),
            &[],
            None,
        )
        .err()
        .expect("the certificate must be rejected");
        assert_eq!(e.kind, IoExceptionKind::SSLException, "{e:?}");
        // HttpConnector treats it as permanent by this word.
        assert!(e.get_message().contains("certificate"), "{e:?}");
        assert!(requests.lock().unwrap().is_empty());
    }

    /// The certificate is for `localhost`; the same server reached by another name is refused.
    #[test]
    fn https_request_with_a_certificate_for_another_name_fails() {
        let (port, requests) = tls_server(OK_CHUNKED);
        let e = open_test(
            &format!("https://127.0.0.1:{port}/"),
            &ProxyInfo::no_proxy(),
            &[],
            Some(test_ca_client_config()),
        )
        .err()
        .expect("the name must be checked");
        assert_eq!(e.kind, IoExceptionKind::SSLException, "{e:?}");
        assert!(e.get_message().contains("certificate"), "{e:?}");
        assert!(requests.lock().unwrap().is_empty());
    }

    /// A plain-HTTP server on an https URL: no fallback to the clear.
    #[test]
    fn https_request_to_a_plain_http_server_fails() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let recorded = seen.clone();
        std::thread::spawn(move || {
            for socket in listener.incoming() {
                let Ok(mut socket) = socket else { return };
                let mut buf = [0u8; 16];
                let n = socket.read(&mut buf).unwrap_or(0);
                recorded.lock().unwrap().push(buf[..n].to_vec());
                let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
            }
        });
        let e = open_test(
            &format!("https://localhost:{port}/"),
            &ProxyInfo::no_proxy(),
            &[],
            Some(test_ca_client_config()),
        )
        .err()
        .expect("TLS must fail");
        assert_eq!(e.kind, IoExceptionKind::SSLException, "{e:?}");
        // What the server saw is a TLS ClientHello, not an HTTP request.
        let seen = seen.lock().unwrap().clone();
        assert!(
            seen.iter().all(|bytes| !bytes.starts_with(b"GET ")),
            "{seen:?}"
        );
    }

    /// An HTTP proxy on 127.0.0.1. `CONNECT` requests are answered with `connect_status` and,
    /// for a 200, tunnelled to the named port on 127.0.0.1; other requests are answered with
    /// "proxied". Returns the port and the request heads the proxy received.
    fn proxy_server(connect_status: &'static str) -> (u16, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let recorded = requests.clone();
        std::thread::spawn(move || {
            for socket in listener.incoming() {
                let Ok(mut client) = socket else { return };
                let head = read_head(&mut client);
                recorded.lock().unwrap().push(head.clone());
                let Some(target) = head
                    .strip_prefix("CONNECT ")
                    .and_then(|rest| rest.split(' ').next())
                else {
                    let _ =
                        client.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\n\r\nproxied");
                    continue;
                };
                let _ = client.write_all(format!("HTTP/1.1 {connect_status}\r\n\r\n").as_bytes());
                if !connect_status.starts_with("200") {
                    continue;
                }
                let target_port: u16 = target.rsplit(':').next().unwrap().parse().unwrap();
                let Ok(mut upstream) = TcpStream::connect(("127.0.0.1", target_port)) else {
                    continue;
                };
                let (mut client_read, mut upstream_write) =
                    (client.try_clone().unwrap(), upstream.try_clone().unwrap());
                std::thread::spawn(move || {
                    let _ = std::io::copy(&mut client_read, &mut upstream_write);
                    let _ = upstream_write.shutdown(Shutdown::Write);
                });
                std::thread::spawn(move || {
                    let _ = std::io::copy(&mut upstream, &mut client);
                    let _ = client.shutdown(Shutdown::Write);
                });
            }
        });
        (port, requests)
    }

    fn proxy_info(port: u16, credentials: &str) -> ProxyInfo {
        super::super::proxy_helper::create_proxy(Some(&format!(
            "http://{credentials}127.0.0.1:{port}"
        )))
        .unwrap()
    }

    /// https through an authenticated proxy that does not ask for credentials: `CONNECT` without
    /// them (the JDK answers only a 407; tests/data/proxy/https-200-creds), then TLS to the
    /// origin inside the tunnel. The origin's request does not go to the proxy.
    #[test]
    fn https_request_through_a_proxy_uses_a_connect_tunnel() {
        let (origin_port, origin_requests) = tls_server(OK_CHUNKED);
        let (proxy_port, proxy_requests) = proxy_server("200 Connection established");
        let connection = open_test(
            &format!("https://localhost:{origin_port}/secret/path"),
            &proxy_info(proxy_port, "user:pass@"),
            &[header("Authorization", "Bearer origin-token")],
            Some(test_ca_client_config()),
        )
        .unwrap();
        assert_eq!(read_body(connection).unwrap(), b"secure");

        let proxy_requests = proxy_requests.lock().unwrap().clone();
        assert_eq!(
            proxy_requests,
            vec![format!(
                "CONNECT localhost:{origin_port} HTTP/1.1\r\n\
                 User-Agent: Java/25.0.2\r\n\
                 Host: localhost:{origin_port}\r\n\
                 Accept: */*\r\n\
                 Proxy-Connection: keep-alive\r\n\r\n"
            )]
        );
        let origin_requests = origin_requests.lock().unwrap().clone();
        assert_eq!(origin_requests.len(), 1);
        assert!(
            origin_requests[0]
                .starts_with("GET /secret/path HTTP/1.1\r\nAuthorization: Bearer origin-token\r\n"),
            "{origin_requests:?}"
        );
        assert!(
            !origin_requests[0].to_ascii_lowercase().contains("proxy-"),
            "{origin_requests:?}"
        );
    }

    /// The certificate is still checked against the origin's name through the tunnel.
    #[test]
    fn https_request_through_a_proxy_still_verifies_the_origin() {
        let (origin_port, origin_requests) = tls_server(OK_CHUNKED);
        let (proxy_port, _) = proxy_server("200 Connection established");
        let e = open_test(
            &format!("https://localhost:{origin_port}/"),
            &proxy_info(proxy_port, ""),
            &[],
            None,
        )
        .err()
        .expect("the certificate must be rejected");
        assert_eq!(e.kind, IoExceptionKind::SSLException, "{e:?}");
        assert!(origin_requests.lock().unwrap().is_empty());
    }

    // Java: sun/net/www/protocol/http/HttpURLConnection.java HttpURLConnection.doTunneling
    #[test]
    fn proxy_that_refuses_the_tunnel_is_an_error() {
        let (origin_port, origin_requests) = tls_server(OK_CHUNKED);
        let (proxy_port, _) = proxy_server("407 Proxy Authentication Required");
        let e = open_test(
            &format!("https://localhost:{origin_port}/"),
            &proxy_info(proxy_port, ""),
            &[],
            Some(test_ca_client_config()),
        )
        .err()
        .expect("the tunnel must fail");
        assert_eq!(
            e.get_message(),
            "Unable to tunnel through proxy. Proxy returns \"HTTP/1.1 407 Proxy Authentication \
             Required\""
        );
        assert!(origin_requests.lock().unwrap().is_empty());
    }

    /// http through a proxy: the absolute form, with the `Proxy-Authorization` that
    /// `HttpConnector` set as a request property, once.
    #[test]
    fn http_request_through_a_proxy_uses_the_absolute_form() {
        let (proxy_port, proxy_requests) = proxy_server("200 Connection established");
        let proxy = proxy_info(proxy_port, "user:pass@");
        let connection = open_test(
            "http://origin.invalid:8080/x?y=1",
            &proxy,
            &[header(
                "Proxy-Authorization",
                &proxy.get_proxy_authorization_header().unwrap(),
            )],
            None,
        )
        .unwrap();
        assert_eq!(read_body(connection).unwrap(), b"proxied");
        assert_eq!(
            proxy_requests.lock().unwrap().clone(),
            vec![
                "GET http://origin.invalid:8080/x?y=1 HTTP/1.1\r\n\
                 Proxy-Authorization: Basic dXNlcjpwYXNz\r\n\
                 Host: origin.invalid:8080\r\n\
                 Accept: */*\r\n\
                 Proxy-Connection: keep-alive\r\n\r\n"
                    .to_string()
            ]
        );
    }
}
