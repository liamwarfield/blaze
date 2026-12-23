//! Port of `HttpConnector`, plus the `URLConnection` / `HttpURLConnection` behaviour it relies
//! on.
//!
//! PORT: Java opens connections with `HttpURLConnection` (redirects disabled). Blaze sends
//! requests through an [`HttpTransport`]; the default is [`UreqTransport`] (blocking, rustls).
//! Transport failures are mapped to the Java exception classes HttpConnector distinguishes
//! (`UnknownHostException`, `SocketTimeoutException`, `SSLException`, ...). Their messages come
//! from the Rust stack, not the JDK.

use std::ffi::OsString;
use std::fs::File;
use std::os::unix::ffi::OsStringExt as _;
use std::sync::Arc;
use std::time::Duration;

use blaze_events::Event;
use blaze_events::handler::EventHandler;
use blaze_util::string_encoding::jni_latin1_chars;

use super::download_progress_event::format_grouped;
use super::http_utils;
use super::proxy_helper::{ProxyHelper, ProxyInfo};
use super::streams::{InputStream, ReadInputStream};
use crate::authandtls::Headers;
use crate::errors::{IoException, IoExceptionKind};
use crate::uri::JavaUri;

/// An open connection with its response (Java `URLConnection`).
pub struct UrlConnection {
    url: JavaUri,
    request_method: String,
    response_code: i32,
    response_message: Option<String>,
    headers: Vec<(String, String)>,
    body: Option<Result<Box<dyn InputStream>, IoException>>,
}

impl UrlConnection {
    /// A connection with a received response.
    pub fn new(
        url: JavaUri,
        response_code: i32,
        response_message: Option<String>,
        headers: Vec<(String, String)>,
        body: Result<Box<dyn InputStream>, IoException>,
    ) -> Self {
        UrlConnection {
            url,
            request_method: "GET".to_string(),
            response_code,
            response_message,
            headers,
            body: Some(body),
        }
    }

    /// `URLConnection.getURL()` as a URI (`HttpUtils.toUri`).
    pub fn get_url(&self) -> &JavaUri {
        &self.url
    }

    pub fn get_request_method(&self) -> &str {
        &self.request_method
    }

    pub fn get_response_code(&self) -> i32 {
        self.response_code
    }

    pub fn get_response_message(&self) -> Option<&str> {
        self.response_message.as_deref()
    }

    /// `getHeaderField(name)`: case-insensitive; the last value wins (as `MessageHeader`).
    pub fn get_header_field(&self, name: &str) -> Option<String> {
        self.headers
            .iter()
            .rev()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.clone())
    }

    pub fn get_content_encoding(&self) -> Option<String> {
        self.get_header_field("content-encoding")
    }

    /// `getInputStream()` (only once).
    pub fn get_input_stream(&mut self) -> Result<Box<dyn InputStream>, IoException> {
        match self.body.take() {
            Some(b) => b,
            None => Err(IoException::new("Stream closed")),
        }
    }

    /// `disconnect()`.
    pub fn disconnect(&mut self) {
        self.body = None;
    }
}

/// Sends one HTTP GET (no redirect following) and returns the response, or a transport error
/// mapped to a Java exception class.
pub trait HttpTransport: Send + Sync {
    fn open(
        &self,
        url: &JavaUri,
        proxy: &ProxyInfo,
        headers: &[(String, String)],
        connect_timeout_ms: i32,
        read_timeout_ms: i32,
    ) -> Result<UrlConnection, IoException>;
}

/// `Sleeper`.
pub trait Sleeper: Send + Sync {
    fn sleep_millis(&self, millis: i64);
}

/// `JavaSleeper`.
pub struct JavaSleeper;

impl Sleeper for JavaSleeper {
    fn sleep_millis(&self, millis: i64) {
        if millis > 0 {
            std::thread::sleep(Duration::from_millis(millis as u64));
        }
    }
}

/// `java.lang.IllegalArgumentException` with its message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IllegalArgumentException(pub String);

/// The names `HttpURLConnection` does not let a caller set (`restrictedHeaders`), lower-cased.
///
/// Bazel does not set `sun.net.http.allowRestrictedHeaders` (nothing in the client's JVM
/// arguments or the server names it), so `allowRestrictedHeaders` is false and the list applies.
// Java: sun/net/www/protocol/http/HttpURLConnection.java HttpURLConnection.restrictedHeaders (JDK 25.0.2, the embedded JDK; read from the class file)
const RESTRICTED_HEADERS: [&str; 12] = [
    "access-control-request-headers",
    "access-control-request-method",
    "connection", // except "Connection: close" (see `is_restricted_header`)
    "content-length",
    "content-transfer-encoding",
    "host",
    "keep-alive",
    "origin",
    "trailer",
    "transfer-encoding",
    "upgrade",
    "via",
];

/// Rejects a header that would break the request head: a name with a line feed or a colon, or a
/// value with a line feed that does not start a continuation line (space or tab).
// Java: sun/net/www/protocol/http/HttpURLConnection.java HttpURLConnection.checkMessageHeader (JDK 25.0.2)
pub fn check_message_header(key: &str, value: &str) -> Result<(), IllegalArgumentException> {
    if key.contains('\n') || key.contains(':') {
        return Err(IllegalArgumentException(format!(
            "Illegal character(s) in message header field: {key}"
        )));
    }
    let bytes = value.as_bytes();
    let mut index = value.find('\n');
    while let Some(lf) = index {
        let next = lf + 1;
        if next < bytes.len() && (bytes[next] == b' ' || bytes[next] == b'\t') {
            // A continuation line: look for the next line feed.
            index = value[next..].find('\n').map(|i| i + next);
            continue;
        }
        return Err(IllegalArgumentException(format!(
            "Illegal character(s) in message header value: {value}"
        )));
    }
    Ok(())
}

/// Whether `HttpURLConnection` silently ignores a caller's attempt to set this header.
// Java: sun/net/www/protocol/http/HttpURLConnection.java HttpURLConnection.isRestrictedHeader (JDK 25.0.2)
pub fn is_restricted_header(key: &str, value: &str) -> bool {
    // key.toLowerCase(Locale.ROOT)
    let key = key.to_lowercase();
    if RESTRICTED_HEADERS.contains(&key.as_str()) {
        // The one value of a restricted header a caller may set is "Connection: close".
        if key == "connection" && value.eq_ignore_ascii_case("close") {
            return false;
        }
        return true;
    } else if key.starts_with("sec-") {
        return true;
    }
    false
}

/// The request properties of an `HttpURLConnection` (`requests`, a `MessageHeader`), with the
/// checks `setRequestProperty` and `addRequestProperty` apply to what a caller sets.
// Java: sun/net/www/protocol/http/HttpURLConnection.java HttpURLConnection.addRequestProperty (JDK 25.0.2)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RequestProperties {
    headers: Vec<(String, String)>,
}

impl RequestProperties {
    /// Validates the header, then asks whether it is restricted: `Err` if invalid, `Ok(false)` if
    /// the header must be ignored.
    // Java: sun/net/www/protocol/http/HttpURLConnection.java HttpURLConnection.isExternalMessageHeaderAllowed
    fn is_external_message_header_allowed(
        key: &str,
        value: &str,
    ) -> Result<bool, IllegalArgumentException> {
        check_message_header(key, value)?;
        Ok(!is_restricted_header(key, value))
    }

    /// Sets the property, replacing the last one of that name (`MessageHeader.set` searches from
    /// the end), or adding it at the end when there is none.
    // Java: sun/net/www/protocol/http/HttpURLConnection.java HttpURLConnection.setRequestProperty
    // Java: sun/net/www/MessageHeader.java:457 MessageHeader.set (JDK 25.0.1)
    pub fn set_request_property(
        &mut self,
        key: &str,
        value: &str,
    ) -> Result<(), IllegalArgumentException> {
        if Self::is_external_message_header_allowed(key, value)? {
            match self
                .headers
                .iter_mut()
                .rev()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
            {
                Some((_, v)) => *v = value.to_string(),
                None => self.headers.push((key.to_string(), value.to_string())),
            }
        }
        Ok(())
    }

    /// Adds the property (`MessageHeader.add`).
    // Java: sun/net/www/protocol/http/HttpURLConnection.java HttpURLConnection.addRequestProperty
    pub fn add_request_property(
        &mut self,
        key: &str,
        value: &str,
    ) -> Result<(), IllegalArgumentException> {
        if Self::is_external_message_header_allowed(key, value)? {
            self.headers.push((key.to_string(), value.to_string()));
        }
        Ok(())
    }

    /// The last value set for `key` (`MessageHeader.findValue`).
    // PORT: `getRequestProperty` hides `Proxy-Authorization` and `Authorization`
    // (EXCLUDE_HEADERS); HttpConnector only asks for `User-Agent`.
    // Java: sun/net/www/protocol/http/HttpURLConnection.java HttpURLConnection.getRequestProperty
    pub fn get_request_property(&self, key: &str) -> Option<&str> {
        self.headers
            .iter()
            .rev()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
    }

    /// The properties in the order they will be written.
    pub fn into_header_lines(self) -> Vec<(String, String)> {
        self.headers
    }
}

/// A `file:` URL connection (`FileURLConnection`): `Content-Length` is the file size and the
/// body is the file; a missing file fails on `getInputStream` with `FileNotFoundException`.
fn open_file_connection(url: &JavaUri) -> UrlConnection {
    let path = url.get_path().unwrap_or_default();
    let mut headers = Vec::new();
    // `new File(path)`: the JDK encodes the file name with `sun.jnu.encoding` (ISO-8859-1 for
    // Bazel's server; jni_util.c getString8859_1Chars), `?` for each UTF-16 unit above U+00FF.
    // The path's chars are the URL's own (internal, from Starlark) or decoded from `%XX` escapes
    // as UTF-8.
    let os_path = OsString::from_vec(jni_latin1_chars(&path).into_owned());
    let body: Result<Box<dyn InputStream>, IoException> = match File::open(&os_path) {
        Ok(f) => {
            if let Ok(m) = f.metadata() {
                headers.push(("content-length".to_string(), m.len().to_string()));
            }
            Ok(Box::new(ReadInputStream::new(f)) as Box<dyn InputStream>)
        }
        Err(e) => Err(IoException::of(
            IoExceptionKind::FileNotFoundException,
            format!(
                "{} ({})",
                path,
                crate::decompressor::compressed_tar::strerror(&e)
            ),
        )),
    };
    UrlConnection::new(url.clone(), 200, Some("OK".to_string()), headers, body)
}

const MAX_ATTEMPTS: i32 = 8;
const MAX_REDIRECTS: i32 = 40;
const MIN_RETRY_DELAY_MS: i32 = 100;
const MIN_CONNECT_TIMEOUT_MS: i32 = 1000;
const MAX_CONNECT_TIMEOUT_MS: i32 = 10000;
const READ_TIMEOUT_MS: i32 = 20000;
const COMPRESSED_EXTENSIONS: [&str; 7] = ["bz2", "gz", "jar", "tgz", "war", "xz", "zip"];

/// `"bazel/" + BlazeVersionInfo.getVersion()`.
pub fn user_agent_value() -> String {
    format!("bazel/{}", crate::BAZEL_VERSION)
}

/// Headers to send for a URL (Java `Function<URI, ImmutableMap<String, List<String>>>`).
///
/// PORT: `Err` is the unchecked `IllegalArgumentException` the Java function can throw
/// (`IoExceptionKind::IllegalArgumentException`: `ImmutableMap.Builder.buildOrThrow` on a
/// repeated header name), which `connect` turns into an `UnrecoverableHttpException`.
pub type HeaderFunction = Arc<dyn Fn(&JavaUri) -> Result<Headers, IoException> + Send + Sync>;

/// Class for establishing connections to HTTP servers for downloading files.
// Java: com/google/devtools/build/lib/bazel/repository/downloader/HttpConnector.java:47 HttpConnector
pub struct HttpConnector {
    event_handler: Arc<dyn EventHandler>,
    proxy_helper: ProxyHelper,
    sleeper: Arc<dyn Sleeper>,
    timeout_scaling: f32,
    max_attempts: i32,
    max_retry_timeout: Duration,
    transport: Arc<dyn HttpTransport>,
}

/// `Math.random()`.
fn java_random() -> f64 {
    (uuid::Uuid::new_v4().as_u128() >> 75) as f64 / (1u64 << 53) as f64
}

impl HttpConnector {
    // Java: com/google/devtools/build/lib/bazel/repository/downloader/HttpConnector.java:71 HttpConnector.<init>
    pub fn new(
        event_handler: Arc<dyn EventHandler>,
        proxy_helper: ProxyHelper,
        sleeper: Arc<dyn Sleeper>,
        timeout_scaling: f32,
        max_attempts: i32,
        max_retry_timeout: Duration,
        transport: Arc<dyn HttpTransport>,
    ) -> Self {
        HttpConnector {
            event_handler,
            proxy_helper,
            sleeper,
            timeout_scaling,
            max_attempts: if max_attempts > 0 {
                max_attempts
            } else {
                MAX_ATTEMPTS
            },
            max_retry_timeout,
            transport,
        }
    }

    fn scale(&self, unscaled: i32) -> i32 {
        (unscaled as f32 * self.timeout_scaling).round() as i32
    }

    fn progress(&self, message: String) {
        self.event_handler.handle(&Event::progress(message));
    }

    // Java: com/google/devtools/build/lib/bazel/repository/downloader/HttpConnector.java:318 HttpConnector.describeHttpResponse
    fn describe_http_response(connection: &UrlConnection) -> String {
        format!(
            "{} returned {} {}",
            connection.get_request_method(),
            connection.get_response_code(),
            connection.get_response_message().unwrap_or("")
        )
    }

    /// Connects to `original_url`, following redirects and retrying transient errors.
    // Java: com/google/devtools/build/lib/bazel/repository/downloader/HttpConnector.java:107 HttpConnector.connect
    pub fn connect(
        &self,
        original_url: &JavaUri,
        request_headers: &HeaderFunction,
    ) -> Result<UrlConnection, IoException> {
        let mut original_url = original_url.clone();
        let mut url = original_url.clone();
        if http_utils::is_protocol(&url, "file") {
            return Ok(open_file_connection(&url));
        }
        let mut suppressions: Vec<IoException> = Vec::new();
        let mut retries = 0;
        let mut redirects = 0;
        let mut connect_timeout = self.scale(MIN_CONNECT_TIMEOUT_MS);
        loop {
            let attempt: Result<Option<UrlConnection>, IoException> = (|| {
                // `createProxyIfNeeded` is inside the `try` whose `catch (IllegalArgumentException
                // e)` (`HttpConnector.java:245-246`) throws `UnrecoverableHttpException` with the
                // same message: a malformed escape in the proxy's user info is not retried.
                let proxy_info = self
                    .proxy_helper
                    .create_proxy_if_needed(&url)
                    .map_err(|e| {
                        if e.kind == IoExceptionKind::IllegalArgumentException {
                            IoException::of(
                                IoExceptionKind::UnrecoverableHttpException,
                                e.get_message(),
                            )
                        } else {
                            e
                        }
                    })?;
                // Java: `catch (IllegalArgumentException e) { throw new
                // UnrecoverableHttpException(e.getMessage()); }` around the whole attempt; the
                // request properties are what throws it (`checkMessageHeader`).
                let illegal_argument = |e: IllegalArgumentException| {
                    IoException::of(IoExceptionKind::UnrecoverableHttpException, e.0)
                };
                let mut request_properties = RequestProperties::default();
                // For HTTP connections through authenticated proxies, set the
                // Proxy-Authorization header.
                if proxy_info.has_credentials() && http_utils::is_protocol(&url, "http") {
                    request_properties
                        .set_request_property(
                            "Proxy-Authorization",
                            &proxy_info.get_proxy_authorization_header().unwrap(),
                        )
                        .map_err(illegal_argument)?;
                }
                let url_path = url.get_path().unwrap_or_default();
                let original_path = original_url.get_path().unwrap_or_default();
                let is_already_compressed = COMPRESSED_EXTENSIONS
                    .contains(&http_utils::get_extension(&url_path).as_str())
                    || COMPRESSED_EXTENSIONS
                        .contains(&http_utils::get_extension(&original_path).as_str());
                // catch (IllegalArgumentException e) { throw new
                // UnrecoverableHttpException(e.getMessage()); }
                let headers = request_headers(&url).map_err(|e| {
                    IoException::of(IoExceptionKind::UnrecoverableHttpException, e.get_message())
                })?;
                for (key, values) in headers {
                    if is_already_compressed && key.eq_ignore_ascii_case("Accept-Encoding") {
                        // We're not going to ask for compression if we're downloading a file
                        // that already appears to be compressed.
                        continue;
                    }
                    for value in values {
                        request_properties
                            .add_request_property(&key, &value)
                            .map_err(illegal_argument)?;
                    }
                }
                if request_properties
                    .get_request_property("User-Agent")
                    .is_none()
                {
                    request_properties
                        .set_request_property("User-Agent", &user_agent_value())
                        .map_err(illegal_argument)?;
                }
                let header_lines = request_properties.into_header_lines();
                // The read timeout is always large because it stays in effect after this
                // method.
                let mut connection = match self.transport.open(
                    &url,
                    &proxy_info,
                    &header_lines,
                    connect_timeout,
                    self.scale(READ_TIMEOUT_MS),
                ) {
                    Ok(c) => c,
                    Err(e) if e.kind == IoExceptionKind::SSLException => {
                        // Check if the exception is due to a permanent error, such as a
                        // certificate validation issue.
                        let m = e.get_message();
                        if m.contains("certificate") || m.contains("CertPathValidatorException") {
                            let message = format!("TLS error: {}", m);
                            self.progress(message.clone());
                            let mut ex = IoException::of(
                                IoExceptionKind::UnrecoverableHttpException,
                                message,
                            );
                            ex.add_suppressed(e);
                            return Err(ex);
                        }
                        return Err(e);
                    }
                    Err(e) if e.kind == IoExceptionKind::UnknownHostException => {
                        let message = format!("Unknown host: {}", e.get_message());
                        self.progress(message.clone());
                        let mut ex =
                            IoException::of(IoExceptionKind::UnrecoverableHttpException, message);
                        ex.add_suppressed(e);
                        return Err(ex);
                    }
                    // An IllegalArgumentException out of `connect()` (a proxy's NTLM type 2
                    // that is not base64, in a tunnel): no retry.
                    // Java: com/google/devtools/build/lib/bazel/repository/downloader/HttpConnector.java:188 HttpConnector.connect
                    Err(e) if e.kind == IoExceptionKind::IllegalArgumentException => {
                        return Err(IoException::of(
                            IoExceptionKind::UnrecoverableHttpException,
                            e.get_message(),
                        ));
                    }
                    Err(e) => return Err(e),
                };
                let code = connection.get_response_code();
                // 206 means partial content and only happens if caller specified Range.
                if code == 200 || code == 206 {
                    Ok(Some(connection))
                } else if code == 301 || code == 302 || code == 303 || code == 307 {
                    read_all_bytes_and_close(&mut connection);
                    redirects += 1;
                    if redirects == MAX_REDIRECTS {
                        self.progress(format!("Redirect loop detected in {}", original_url));
                        return Err(IoException::of(
                            IoExceptionKind::UnrecoverableHttpException,
                            "Redirect loop detected",
                        ));
                    }
                    url = http_utils::get_location(
                        connection.get_header_field("Location").as_deref(),
                        connection.get_url(),
                    )?;
                    if code == 301 {
                        original_url = url.clone();
                    }
                    Ok(None)
                } else if code == 403 || code == 408 || code == 429 {
                    // 403: BitBucket + Amazon AWS downloads frequently flake with this code.
                    // 408: the client MAY repeat that request on a new connection.
                    // 429: could result from Bazel temporarily overloading the server.
                    Err(IoException::new(Self::describe_http_response(&connection)))
                } else if code < 500 || code == 501 || code == 505 {
                    // This is a permanent error so we're not going to retry.
                    read_all_bytes_and_close(&mut connection);
                    if code == 404 || code == 410 {
                        return Err(IoException::of(
                            IoExceptionKind::FileNotFoundException,
                            Self::describe_http_response(&connection),
                        ));
                    }
                    Err(IoException::of(
                        IoExceptionKind::UnrecoverableHttpException,
                        Self::describe_http_response(&connection),
                    ))
                } else {
                    // However we will retry on some 5xx errors, particularly 500, 502 and 503.
                    Err(IoException::new(Self::describe_http_response(&connection)))
                }
            })();
            let mut e = match attempt {
                Ok(Some(c)) => return Ok(c),
                Ok(None) => continue,
                Err(e)
                    if e.kind == IoExceptionKind::UnrecoverableHttpException
                        || e.kind == IoExceptionKind::FileNotFoundException =>
                {
                    return Err(e);
                }
                Err(e) => e,
            };
            // We don't respect the Retry-After header because it's rarely used and tends to be
            // too conservative when it is. We use exponential backoff with jitter.
            let mut raw_timeout = (MIN_RETRY_DELAY_MS as f64) * 2f64.powi(retries);
            if !self.max_retry_timeout.is_zero() {
                raw_timeout = raw_timeout.min(self.max_retry_timeout.as_millis() as f64);
            }
            let mut timeout = ((0.75 + java_random() / 2.0) * raw_timeout) as i64;
            if e.kind == IoExceptionKind::SocketTimeoutException {
                self.progress(format!("Timeout connecting to {}", url));
                connect_timeout = (connect_timeout * 2).min(self.scale(MAX_CONNECT_TIMEOUT_MS));
                // If we got connect timeout, we're already doing exponential backoff, so no
                // point in sleeping too.
                timeout = 1;
            } else if e.kind == IoExceptionKind::InterruptedIOException {
                return Err(e);
            }
            retries += 1;
            if retries == self.max_attempts {
                if e.kind == IoExceptionKind::SocketTimeoutException {
                    // Not an external interruption, but simply a failed download due to some
                    // server timing out. So rethrow it as an ordinary IOException.
                    e = IoException {
                        kind: IoExceptionKind::IOException,
                        message: e.message.clone(),
                        suppressed: Vec::new(),
                    };
                } else {
                    self.progress(format!("Error connecting to {}: {}", url, e.get_message()));
                }
                for s in suppressions {
                    e.add_suppressed(s);
                }
                return Err(e);
            }
            suppressions.push(e);
            self.progress(format!(
                "Failed to connect to {} trying again in {}ms",
                url,
                format_grouped(timeout)
            ));
            url = original_url.clone();
            self.sleeper.sleep_millis(timeout);
        }
    }
}

/// Exhausts all bytes in an HTTP response.
fn read_all_bytes_and_close(connection: &mut UrlConnection) {
    if let Ok(mut s) = connection.get_input_stream() {
        let mut buf = [0u8; 8192];
        while let Ok(n) = s.read(&mut buf) {
            if n == 0 {
                break;
            }
        }
        let _ = s.close();
    }
}

/// Default transport handle.
pub fn default_transport() -> Arc<dyn HttpTransport> {
    Arc::new(super::socket_transport::SocketTransport)
}
