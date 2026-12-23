//! Port of `HttpConnectorMultiplexerTest`.

mod downloader_support;

use std::collections::HashMap;
use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;

use blaze_repo_fetch::authandtls::{Headers, StaticCredentials};
use blaze_repo_fetch::cache::KeyType;
use blaze_repo_fetch::downloader::Checksum;
use blaze_repo_fetch::downloader::http_connector::{HttpConnector, HttpTransport, UrlConnection};
use blaze_repo_fetch::downloader::http_connector_multiplexer::{
    HttpConnectorMultiplexer, get_header_function,
};
use blaze_repo_fetch::downloader::http_stream::{HttpStream, HttpStreamFactory};
use blaze_repo_fetch::downloader::proxy_helper::{ProxyHelper, ProxyInfo};
use blaze_repo_fetch::downloader::streams::{ReadInputStream, transfer_to};
use blaze_repo_fetch::errors::IoException;
use blaze_repo_fetch::uri::JavaUri;
use downloader_support::{ManualClock, ManualSleeper, RecordingHandler};
use parking_lot::Mutex;

const TEST_URL: &str = "http://test.example";

/// Stands in for the mocked `HttpConnector.connect`: a transport that fails with "oops".
struct FailingTransport {
    calls: Mutex<usize>,
}

impl HttpTransport for FailingTransport {
    fn open(
        &self,
        _url: &JavaUri,
        _proxy: &ProxyInfo,
        _headers: &[(String, String)],
        _connect_timeout_ms: i32,
        _read_timeout_ms: i32,
    ) -> Result<UrlConnection, IoException> {
        *self.calls.lock() += 1;
        Err(IoException::new("oops"))
    }
}

fn multiplexer(transport: Arc<dyn HttpTransport>) -> HttpConnectorMultiplexer {
    let handler = RecordingHandler::new();
    let clock = ManualClock::new();
    let connector = HttpConnector::new(
        handler.clone(),
        ProxyHelper::new(HashMap::new()),
        ManualSleeper::new(clock.clone()),
        1.0,
        0,
        Duration::ZERO,
        transport,
    );
    HttpConnectorMultiplexer::new(
        handler.clone(),
        Arc::new(connector),
        HttpStreamFactory {
            clock,
            event_handler: handler,
        },
    )
}

fn headers(pairs: &[(&str, &str)]) -> Headers {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), vec![v.to_string()]))
        .collect()
}

#[test]
#[should_panic(expected = "IllegalArgumentException")]
fn ftp_url_throws_iae() {
    let m = multiplexer(Arc::new(FailingTransport {
        calls: Mutex::new(0),
    }));
    let _ = m.connect(
        &JavaUri::create("ftp://lol.example").unwrap(),
        None,
        &Headers::new(),
        Arc::new(StaticCredentials::empty()),
        None,
    );
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/repository/downloader/HttpConnectorMultiplexerTest.java:102 HttpConnectorMultiplexerTest.threadIsInterrupted_throwsIeProntoAndDoesNothingElse
#[test]
fn thread_is_interrupted_throws_ie_pronto_and_does_nothing_else() {
    let transport = Arc::new(FailingTransport {
        calls: Mutex::new(0),
    });
    let m = multiplexer(transport.clone());
    let was_interrupted = std::thread::scope(|scope| {
        scope
            .spawn(|| {
                blaze_shell::thread_interrupt::interrupt_current();
                match m.connect(
                    &JavaUri::create("http://lol.example").unwrap(),
                    None,
                    &Headers::new(),
                    Arc::new(StaticCredentials::empty()),
                    None,
                ) {
                    // catch (InterruptedIOException ignored) { return; }
                    Err(e)
                        if e.kind
                            == blaze_repo_fetch::errors::IoExceptionKind::InterruptedIOException =>
                    {
                        true
                    }
                    _ => false,
                }
            })
            .join()
            .unwrap()
    });
    assert!(was_interrupted);
    // verifyNoInteractions(connector)
    assert_eq!(*transport.calls.lock(), 0);
}

const TEST_DATA: &[u8] = b"test_data";

/// Java's `DUMMY_CHECKSUM`.
const DUMMY_CHECKSUM: &str = "abcdabcdabcdabcdabcdabcdabcdabcdabcdabcdabcdabcdabcdabcdabcdabcd";

/// The SHA-256 of [`TEST_DATA`].
const TEST_DATA_SHA256: &str = "e7d87b738825c33824cf3fd32b7314161fc8c425129163ff5e7260fc7288da36";

/// Stands in for the mocked `HttpConnector.connect` of Java's `before`: answers [`TEST_URL`]
/// with a 200 response whose body is [`TEST_DATA`], and records the URLs it was asked for.
struct TestDataTransport {
    urls: Mutex<Vec<String>>,
}

impl HttpTransport for TestDataTransport {
    fn open(
        &self,
        url: &JavaUri,
        _proxy: &ProxyInfo,
        _headers: &[(String, String)],
        _connect_timeout_ms: i32,
        _read_timeout_ms: i32,
    ) -> Result<UrlConnection, IoException> {
        self.urls.lock().push(url.to_string());
        Ok(UrlConnection::new(
            url.clone(),
            200,
            None,
            Vec::new(),
            Ok(Box::new(ReadInputStream::new(Cursor::new(
                TEST_DATA.to_vec(),
            )))),
        ))
    }
}

fn to_byte_array(stream: &mut HttpStream) -> Result<Vec<u8>, IoException> {
    let mut out = Vec::new();
    transfer_to(stream, &mut out)?;
    Ok(out)
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/repository/downloader/HttpConnectorMultiplexerTest.java:128 HttpConnectorMultiplexerTest.success
//
// PORT: Java mocks `HttpStream.Factory`, so the stream it returns does not check
// `DUMMY_CHECKSUM`; Blaze's factory is the real one, which does. The test therefore connects
// twice: with the true SHA-256 of `TEST_DATA` the bytes read are `TEST_DATA` and the connector
// was asked for `TEST_URL` once (`verify(connector).connect`, `verifyNoMoreInteractions`); with
// `DUMMY_CHECKSUM` the connection fails on that checksum, which shows the checksum given to
// `connect` reached the factory (`verify(streamFactory).create(..., eq(DUMMY_CHECKSUM), ...)`).
#[test]
fn success() {
    let transport = Arc::new(TestDataTransport {
        urls: Mutex::new(Vec::new()),
    });
    let m = multiplexer(transport.clone());
    let test_url = JavaUri::create(TEST_URL).unwrap();

    let checksum = Checksum::from_string(KeyType::SHA256, TEST_DATA_SHA256).unwrap();
    let mut stream = m
        .connect(
            &test_url,
            Some(&checksum),
            &Headers::new(),
            Arc::new(StaticCredentials::empty()),
            None,
        )
        .unwrap();
    assert_eq!(to_byte_array(&mut stream).unwrap(), TEST_DATA);
    assert_eq!(*transport.urls.lock(), vec![test_url.to_string()]);

    // A body shorter than `PRECHECK_BYTES` is checked while the stream is made
    // (HttpStream.java:119-129), so `connect` itself fails on the checksum.
    let dummy_checksum = Checksum::from_string(KeyType::SHA256, DUMMY_CHECKSUM).unwrap();
    let e = match m.connect(
        &test_url,
        Some(&dummy_checksum),
        &Headers::new(),
        Arc::new(StaticCredentials::empty()),
        None,
    ) {
        Ok(_) => panic!("expected the checksum to fail"),
        Err(e) => e,
    };
    assert!(
        e.get_message().contains(&format!(
            "Checksum was {TEST_DATA_SHA256} but wanted {DUMMY_CHECKSUM}"
        )),
        "{e}"
    );
    assert_eq!(
        *transport.urls.lock(),
        vec![test_url.to_string(), test_url.to_string()]
    );
}

#[test]
fn failure() {
    let transport = Arc::new(FailingTransport {
        calls: Mutex::new(0),
    });
    let m = multiplexer(transport.clone());
    let e = m
        .connect(
            &JavaUri::create(TEST_URL).unwrap(),
            None,
            &Headers::new(),
            Arc::new(StaticCredentials::empty()),
            None,
        )
        .err()
        .unwrap();
    assert!(e.get_message().contains("oops"), "{}", e);
}

fn sorted(h: Headers) -> Vec<(String, Vec<String>)> {
    let mut v: Vec<_> = h.into_iter().collect();
    v.sort();
    v
}

#[test]
fn test_header_computation_function() {
    let handler = RecordingHandler::new();
    let base_headers = headers(&[("Accept-Encoding", "gzip"), ("User-Agent", "Bazel/testing")]);
    let mut additional: HashMap<JavaUri, Headers> = HashMap::new();
    additional.insert(
        JavaUri::create("http://hosting.example.com/user/foo/file.txt").unwrap(),
        headers(&[("Authentication", "Zm9vOmZvb3NlY3JldA==")]),
    );

    let header_function = get_header_function(
        base_headers.clone(),
        Arc::new(StaticCredentials::new(additional.clone())),
        handler.clone(),
    );
    let apply = |f: &blaze_repo_fetch::downloader::http_connector::HeaderFunction, u: &str| {
        sorted(f(&JavaUri::create(u).unwrap()).unwrap())
    };

    // Unrelated URL
    assert_eq!(
        apply(&header_function, "http://example.org/some/path/file.txt"),
        sorted(base_headers.clone())
    );
    // With auth headers
    assert_eq!(
        apply(
            &header_function,
            "http://hosting.example.com/user/foo/file.txt"
        ),
        sorted(headers(&[
            ("Accept-Encoding", "gzip"),
            ("User-Agent", "Bazel/testing"),
            ("Authentication", "Zm9vOmZvb3NlY3JldA=="),
        ]))
    );
    // Other hosts
    for u in [
        "http://hosting2.example.com/user/foo/file.txt",
        "http://sub.hosting.example.com/user/foo/file.txt",
        "http://example.com/user/foo/file.txt",
        "http://hosting.example.com.evil.example/user/foo/file.txt",
    ] {
        assert_eq!(
            apply(&header_function, u),
            sorted(base_headers.clone()),
            "{}",
            u
        );
    }

    // Verify that URL-specific headers overwrite
    let annon_auth = headers(&[("Authentication", "YW5vbnltb3VzOmZvb0BleGFtcGxlLm9yZw==")]);
    let combined = get_header_function(
        annon_auth.clone(),
        Arc::new(StaticCredentials::new(additional)),
        handler,
    );
    assert_eq!(
        apply(&combined, "http://hosting.example.com/user/foo/file.txt"),
        sorted(headers(&[("Authentication", "Zm9vOmZvb3NlY3JldA==")]))
    );
    assert_eq!(
        apply(&combined, "http://unreleated.example.org/user/foo/file.txt"),
        sorted(annon_auth)
    );
}
