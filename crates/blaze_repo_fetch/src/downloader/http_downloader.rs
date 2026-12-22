//! Ports of `Downloader`, `DelegatingDownloader` and `HttpDownloader`.

use std::collections::HashMap;
use std::io::Write as _;
use std::sync::Arc;
use std::time::Duration;

use blaze_events::Event;
use blaze_events::handler::ExtendedEventHandler;
use blaze_events::ui::{Clock, JavaClock};
use blaze_util::concurrent::interruptible_wait::Monitor;
use parking_lot::RwLock;

use super::checksum::Checksum;
use super::download_progress_event::FetchEvent;
use super::http_connector::{
    HttpConnector, HttpTransport, JavaSleeper, Sleeper, default_transport,
};
use super::http_connector_multiplexer::HttpConnectorMultiplexer;
use super::http_stream::{HttpStream, HttpStreamFactory};
use super::proxy_helper::ProxyHelper;
use super::streams::{InputStream, transfer_to};
use crate::authandtls::{Credentials, Headers};
use crate::errors::{IoException, IoExceptionKind};
use crate::uri::{JavaUri, uri_list_to_string};
use blaze_vfs::Path;

/// Interface for implementing the download of a file.
// Java: com/google/devtools/build/lib/bazel/repository/downloader/Downloader.java:28 Downloader
pub trait Downloader: Send + Sync {
    /// Downloads a file and writes it to `output`. On failure the output file is in an
    /// undefined state.
    fn download(
        &self,
        urls: &[JavaUri],
        headers: &Headers,
        credentials: Arc<dyn Credentials>,
        checksum: Option<&Checksum>,
        canonical_id: &str,
        output: &Path,
        event_handler: Arc<dyn ExtendedEventHandler>,
        client_env: &HashMap<String, String>,
        type_: Option<&str>,
        context: &str,
    ) -> Result<(), IoException>;
}

/// A [`Downloader`] that delegates to another one (mutable dependency injection).
// Java: com/google/devtools/build/lib/bazel/repository/downloader/DelegatingDownloader.java:29 DelegatingDownloader
pub struct DelegatingDownloader {
    default_delegate: Arc<dyn Downloader>,
    delegate: RwLock<Option<Arc<dyn Downloader>>>,
}

impl DelegatingDownloader {
    // Java: com/google/devtools/build/lib/bazel/repository/downloader/DelegatingDownloader.java:35 DelegatingDownloader.<init>
    pub fn new(default_delegate: Arc<dyn Downloader>) -> Self {
        DelegatingDownloader {
            default_delegate,
            delegate: RwLock::new(None),
        }
    }

    /// Sets the delegate; `None` restores the default delegate.
    // Java: com/google/devtools/build/lib/bazel/repository/downloader/DelegatingDownloader.java:43 DelegatingDownloader.setDelegate
    pub fn set_delegate(&self, delegate: Option<Arc<dyn Downloader>>) {
        *self.delegate.write() = delegate;
    }
}

impl Downloader for DelegatingDownloader {
    // Java: com/google/devtools/build/lib/bazel/repository/downloader/DelegatingDownloader.java:48 DelegatingDownloader.download
    fn download(
        &self,
        urls: &[JavaUri],
        headers: &Headers,
        credentials: Arc<dyn Credentials>,
        checksum: Option<&Checksum>,
        canonical_id: &str,
        output: &Path,
        event_handler: Arc<dyn ExtendedEventHandler>,
        client_env: &HashMap<String, String>,
        type_: Option<&str>,
        context: &str,
    ) -> Result<(), IoException> {
        let downloader = self
            .delegate
            .read()
            .clone()
            .unwrap_or_else(|| self.default_delegate.clone());
        downloader.download(
            urls,
            headers,
            credentials,
            checksum,
            canonical_id,
            output,
            event_handler,
            client_env,
            type_,
            context,
        )
    }
}

/// A fair counting semaphore (`java.util.concurrent.Semaphore`, `new Semaphore(n, true)`):
/// permits go to the callers of `acquire` in the order they arrived; a caller that finds others
/// already waiting queues behind them even when a permit is free (`FairSync.tryAcquireShared`,
/// `hasQueuedPredecessors`).
// Java (JDK 25.0.1): java/util/concurrent/Semaphore.java:242 Semaphore.FairSync
// Java (JDK 25.0.1): java/util/concurrent/Semaphore.java:317 Semaphore.acquire
// Java (JDK 25.0.1): java/util/concurrent/Semaphore.java:431 Semaphore.release
struct Semaphore {
    state: Arc<Monitor<SemaphoreState>>,
}

struct SemaphoreState {
    permits: i32,
    /// The ticket the next arriving caller of `acquire` draws.
    next_ticket: u64,
    /// The tickets of the callers still waiting, in arrival order.
    queue: std::collections::VecDeque<u64>,
}

/// Java's `InterruptedException` out of [`Semaphore::acquire`].
struct AcquireInterrupted;

impl Semaphore {
    fn new(permits: i32) -> Semaphore {
        Semaphore {
            state: Monitor::new(SemaphoreState {
                permits,
                next_ticket: 0,
                queue: std::collections::VecDeque::new(),
            }),
        }
    }

    /// `acquire()`: takes a permit, waiting for one if none is free. An interrupt of the
    /// calling thread, set before the call (even with a permit free) or arriving during the
    /// wait, takes no permit, clears the thread's status and is `Err`.
    // Java (JDK 25.0.1): java/util/concurrent/locks/AbstractQueuedSynchronizer.java:1135
    // AbstractQueuedSynchronizer.acquireSharedInterruptibly
    fn acquire(&self) -> Result<(), AcquireInterrupted> {
        if blaze_shell::thread_interrupt::interrupted() {
            return Err(AcquireInterrupted);
        }
        let mut state = self.state.lock();
        let ticket = state.next_ticket;
        state.next_ticket += 1;
        state.queue.push_back(ticket);
        let turn = self.state.wait_while_interruptibly(
            &mut state,
            |s| !(s.queue.front() == Some(&ticket) && s.permits > 0),
            None,
        );
        if turn.is_err() {
            // The interrupted caller leaves the queue; the one behind it may now be first.
            state.queue.retain(|t| *t != ticket);
            drop(state);
            self.state.signal_all();
            return Err(AcquireInterrupted);
        }
        state.queue.pop_front();
        state.permits -= 1;
        drop(state);
        // With more permits free, the next in line may go too.
        self.state.signal_all();
        Ok(())
    }

    /// `release()`.
    fn release(&self) {
        self.state.lock().permits += 1;
        self.state.signal_all();
    }
}

/// The `finally` of one URL's attempt (`HttpDownloader.java:203-207`): gives the permit back and
/// then posts the `FetchEvent`, on every way out of the attempt, an unwinding panic (Java's
/// unchecked exception) included. Created right after the permit is taken.
struct UrlAttempt<'a> {
    semaphore: &'a Semaphore,
    event_handler: &'a dyn ExtendedEventHandler,
    url: &'a JavaUri,
    report_progress_events: bool,
    success: bool,
}

impl Drop for UrlAttempt<'_> {
    // Java: com/google/devtools/build/lib/bazel/repository/downloader/HttpDownloader.java:203 HttpDownloader.downloadFromUrls
    fn drop(&mut self) {
        self.semaphore.release();
        if self.report_progress_events {
            self.event_handler.post(Arc::new(FetchEvent {
                url: self.url.to_string(),
                downloader: "HTTP",
                success: self.success,
            }));
        }
    }
}

/// HTTP implementation of [`Downloader`].
// Java: com/google/devtools/build/lib/bazel/repository/downloader/HttpDownloader.java:49 HttpDownloader
pub struct HttpDownloader {
    semaphore: Semaphore,
    timeout_scaling: f32,
    max_attempts: i32,
    max_retry_timeout: Duration,
    clock: Arc<dyn Clock>,
    sleeper: Arc<dyn Sleeper>,
    transport: Arc<dyn HttpTransport>,
}

impl HttpDownloader {
    // Java: com/google/devtools/build/lib/bazel/repository/downloader/HttpDownloader.java:58 HttpDownloader.<init>
    pub fn new(
        max_attempts: i32,
        max_retry_timeout: Duration,
        max_parallel_downloads: i32,
        timeout_scaling: f32,
    ) -> Self {
        HttpDownloader {
            semaphore: Semaphore::new(max_parallel_downloads),
            timeout_scaling,
            max_attempts,
            max_retry_timeout,
            clock: Arc::new(JavaClock),
            sleeper: Arc::new(JavaSleeper),
            transport: default_transport(),
        }
    }

    /// `new HttpDownloader()`: `(0, Duration.ZERO, 8, 1.0f)`.
    pub fn default_downloader() -> Self {
        Self::new(0, Duration::ZERO, 8, 1.0)
    }

    /// Test hook: replaces the clock, sleeper and transport.
    pub fn with_test_hooks(
        mut self,
        clock: Arc<dyn Clock>,
        sleeper: Arc<dyn Sleeper>,
        transport: Option<Arc<dyn HttpTransport>>,
    ) -> Self {
        self.clock = clock;
        self.sleeper = sleeper;
        if let Some(t) = transport {
            self.transport = t;
        }
        self
    }

    /// Downloads the contents of the first of the given URLs that succeeds into memory. If all
    /// fail, the last failure is returned with the earlier ones suppressed.
    // Java: com/google/devtools/build/lib/bazel/repository/downloader/HttpDownloader.java:114 HttpDownloader.downloadAndRead
    pub fn download_and_read(
        &self,
        urls: &[JavaUri],
        credentials: Arc<dyn Credentials>,
        checksum: Option<&Checksum>,
        event_handler: Arc<dyn ExtendedEventHandler>,
        client_env: &HashMap<String, String>,
    ) -> Result<Vec<u8>, IoException> {
        assert!(
            !urls.is_empty(),
            "IllegalArgumentException: Cannot download from an empty list of URLs"
        );
        self.download_from_urls(
            urls,
            &Headers::new(),
            credentials,
            checksum,
            None,
            event_handler,
            client_env,
            false,
            &mut |payload| {
                let mut out = Vec::new();
                transfer_to(payload, &mut out)?;
                Ok(out)
            },
            &|io_exceptions| last_download_exception(io_exceptions),
        )
    }

    // Java: com/google/devtools/build/lib/bazel/repository/downloader/HttpDownloader.java:156 HttpDownloader.downloadFromUrls
    fn download_from_urls<T>(
        &self,
        urls: &[JavaUri],
        headers: &Headers,
        credentials: Arc<dyn Credentials>,
        checksum: Option<&Checksum>,
        type_: Option<&str>,
        event_handler: Arc<dyn ExtendedEventHandler>,
        client_env: &HashMap<String, String>,
        report_progress_events: bool,
        processor: &mut dyn FnMut(&mut HttpStream) -> Result<T, IoException>,
        on_all_urls_failed: &dyn Fn(Vec<IoException>) -> IoException,
    ) -> Result<T, IoException> {
        let multiplexer = self.set_up_connector_multiplexer(event_handler.clone(), client_env);
        let mut io_exceptions: Vec<IoException> = Vec::new();
        for url in urls {
            if self.semaphore.acquire().is_err() {
                // `semaphore.acquire()` is before the `try`: its `InterruptedException` leaves the
                // method with no permit to give back and no `FetchEvent`. An interrupt is carried
                // as `InterruptedIOException` in this crate (see `HttpConnectorMultiplexer`).
                return Err(IoException::without_message(
                    IoExceptionKind::InterruptedIOException,
                ));
            }
            let mut attempt = UrlAttempt {
                semaphore: &self.semaphore,
                event_handler: &*event_handler,
                url,
                report_progress_events,
                success: false,
            };
            let result =
                match multiplexer.connect(url, checksum, headers, credentials.clone(), type_) {
                    Ok(mut payload) => {
                        let r = processor(&mut payload);
                        if r.is_ok() {
                            attempt.success = true;
                        }
                        let closed = payload.close();
                        match (r, closed) {
                            (Ok(v), Ok(())) => Ok(v),
                            (Ok(_), Err(e)) => Err(e),
                            (Err(mut e), Err(e2)) => {
                                e.add_suppressed(e2);
                                Err(e)
                            }
                            (Err(e), Ok(())) => Err(e),
                        }
                    }
                    Err(e) => Err(e),
                };
            // The `catch` clauses run before the `finally` (`attempt`'s drop): a failure's warning
            // comes before the `FetchEvent`.
            match result {
                Ok(v) => return Ok(v),
                Err(e) if e.kind == IoExceptionKind::SocketTimeoutException => {
                    // Not an external interruption, but simply a failed download due to some
                    // server timing out. So treat it as an ordinary IOException.
                    record_failure(
                        &mut io_exceptions,
                        IoException::wrapping(&e),
                        url,
                        &*event_handler,
                        report_progress_events,
                    );
                }
                Err(e) if e.kind == IoExceptionKind::InterruptedIOException => return Err(e),
                Err(e) => record_failure(
                    &mut io_exceptions,
                    e,
                    url,
                    &*event_handler,
                    report_progress_events,
                ),
            }
            drop(attempt);
        }
        Err(on_all_urls_failed(io_exceptions))
    }

    // Java: com/google/devtools/build/lib/bazel/repository/downloader/HttpDownloader.java:269 HttpDownloader.setUpConnectorMultiplexer
    fn set_up_connector_multiplexer(
        &self,
        event_handler: Arc<dyn ExtendedEventHandler>,
        client_env: &HashMap<String, String>,
    ) -> HttpConnectorMultiplexer {
        let proxy_helper = ProxyHelper::new(client_env.clone());
        let plain: Arc<dyn blaze_events::handler::EventHandler> =
            Arc::new(ExtendedAsPlain(event_handler.clone()));
        let connector = HttpConnector::new(
            plain.clone(),
            proxy_helper,
            self.sleeper.clone(),
            self.timeout_scaling,
            self.max_attempts,
            self.max_retry_timeout,
            self.transport.clone(),
        );
        let http_stream_factory = HttpStreamFactory {
            clock: self.clock.clone(),
            event_handler,
        };
        HttpConnectorMultiplexer::new(plain, Arc::new(connector), http_stream_factory)
    }
}

/// Adapts an `ExtendedEventHandler` to the plain `EventHandler` the connector takes.
struct ExtendedAsPlain(Arc<dyn ExtendedEventHandler>);

impl blaze_events::handler::EventHandler for ExtendedAsPlain {
    fn handle(&self, event: &Event) {
        self.0.handle(event)
    }
}

// Java: com/google/devtools/build/lib/bazel/repository/downloader/HttpDownloader.java:211 HttpDownloader.recordFailure
fn record_failure(
    io_exceptions: &mut Vec<IoException>,
    failure: IoException,
    url: &JavaUri,
    event_handler: &dyn ExtendedEventHandler,
    report_progress_events: bool,
) {
    if report_progress_events {
        event_handler.handle(&Event::warn(format!(
            "Download from {} failed: {} {}",
            url,
            failure.class_string(),
            failure.get_message()
        )));
    }
    io_exceptions.push(failure);
}

// Java: com/google/devtools/build/lib/bazel/repository/downloader/HttpDownloader.java:240 HttpDownloader.aggregatedDownloadException
fn aggregated_download_exception(
    urls: &[JavaUri],
    destination: &Path,
    io_exceptions: Vec<IoException>,
) -> IoException {
    let mut exception = IoException::new(format!(
        "Error downloading {} to {}{}",
        uri_list_to_string(urls),
        destination,
        match io_exceptions.last() {
            None => String::new(),
            Some(e) => format!(": {}", e.get_message()),
        }
    ));
    for cause in io_exceptions {
        exception.add_suppressed(cause);
    }
    exception
}

// Java: com/google/devtools/build/lib/bazel/repository/downloader/HttpDownloader.java:261 HttpDownloader.lastDownloadException
fn last_download_exception(mut io_exceptions: Vec<IoException>) -> IoException {
    let mut last = io_exceptions.pop().expect("non-empty");
    for e in io_exceptions {
        last.add_suppressed(e);
    }
    last
}

impl Downloader for HttpDownloader {
    // Java: com/google/devtools/build/lib/bazel/repository/downloader/HttpDownloader.java:73 HttpDownloader.download
    fn download(
        &self,
        urls: &[JavaUri],
        headers: &Headers,
        credentials: Arc<dyn Credentials>,
        checksum: Option<&Checksum>,
        _canonical_id: &str,
        destination: &Path,
        event_handler: Arc<dyn ExtendedEventHandler>,
        client_env: &HashMap<String, String>,
        type_: Option<&str>,
        _context: &str,
    ) -> Result<(), IoException> {
        // Stream the payload straight to the destination file and report progress to the CLI.
        // On total failure, wrap every per-URL failure in a single new IOException naming the
        // URLs and the destination.
        self.download_from_urls(
            urls,
            headers,
            credentials,
            checksum,
            type_,
            event_handler,
            client_env,
            true,
            &mut |payload| {
                let mut out = destination.get_output_stream()?;
                transfer_to(payload, &mut out)?;
                out.flush()?;
                Ok(())
            },
            &|io_exceptions| aggregated_download_exception(urls, destination, io_exceptions),
        )
    }
}

#[cfg(test)]
mod tests {
    //! The permit of `downloadFromUrls` around a panic and an interrupt (Blaze's own tests; Java
    //! has none for these paths: its `finally` and `Semaphore` cover them).

    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::mpsc;
    use std::time::Duration;

    use blaze_events::StoredEventHandler;
    use blaze_shell::ThreadInterrupt;

    use super::*;
    use crate::authandtls::StaticCredentials;

    /// `downloadFromUrls` of `url` with `report_progress_events` set and a processor that returns
    /// nothing; the multiplexer panics for a scheme it does not support (its precondition, Java's
    /// `IllegalArgumentException`), which is inside the permit.
    fn attempt(
        downloader: &HttpDownloader,
        url: &str,
        handler: Arc<StoredEventHandler>,
    ) -> Result<(), IoException> {
        downloader.download_from_urls(
            &[JavaUri::create(url).unwrap()],
            &Headers::new(),
            Arc::new(StaticCredentials::empty()),
            None,
            None,
            handler,
            &HashMap::new(),
            true,
            &mut |_| Ok(()),
            &|io_exceptions| last_download_exception(io_exceptions),
        )
    }

    fn fetch_events(handler: &StoredEventHandler) -> Vec<String> {
        handler
            .get_posts()
            .iter()
            .map(|p| format!("{p:?}"))
            .collect()
    }

    #[test]
    fn permit_is_given_back_when_a_download_panics() {
        let downloader = Arc::new(HttpDownloader::new(0, Duration::ZERO, 1, 1.0));
        let handler = Arc::new(StoredEventHandler::new());
        let first = catch_unwind(AssertUnwindSafe(|| {
            attempt(&downloader, "ftp://host.invalid/a", handler.clone())
        }));
        assert!(
            first.is_err(),
            "the unsupported scheme panics inside the permit"
        );
        // Java's `finally` posts the event for an unchecked exception too.
        let events = fetch_events(&handler);
        assert_eq!(events.len(), 1, "{events:?}");
        assert!(events[0].contains("success: false"), "{events:?}");

        // The single permit is free again: a second download gets it (before the fix it waited
        // for ever).
        let (tx, rx) = mpsc::channel();
        let second = downloader.clone();
        let second_handler = handler.clone();
        std::thread::spawn(move || {
            let r = catch_unwind(AssertUnwindSafe(|| {
                attempt(&second, "ftp://host.invalid/b", second_handler)
            }));
            let _ = tx.send(r.is_err());
        });
        let panicked = rx
            .recv_timeout(Duration::from_secs(60))
            .expect("the second download got no permit");
        assert!(panicked, "the second download reached the multiplexer");
        assert_eq!(fetch_events(&handler).len(), 2);
    }

    #[test]
    fn interrupted_waiter_throws_and_takes_no_permit() {
        let downloader = Arc::new(HttpDownloader::new(0, Duration::ZERO, 1, 1.0));
        // Hold the only permit.
        assert!(downloader.semaphore.acquire().is_ok());
        let handler = Arc::new(StoredEventHandler::new());
        let (tx_thread, rx_thread) = mpsc::channel();
        let (tx, rx) = mpsc::channel();
        let waiter = downloader.clone();
        let waiter_handler = handler.clone();
        std::thread::spawn(move || {
            tx_thread.send(ThreadInterrupt::current()).unwrap();
            let r = attempt(&waiter, "ftp://host.invalid/a", waiter_handler);
            let still_set = blaze_shell::thread_interrupt::is_current_interrupted();
            let _ = tx.send((r, still_set));
        });
        let thread = rx_thread.recv().unwrap();
        // Let the waiter reach the wait (the result is the same if the interrupt comes first).
        std::thread::sleep(Duration::from_millis(100));
        thread.interrupt();
        let (r, still_set) = rx
            .recv_timeout(Duration::from_secs(60))
            .expect("the interrupted waiter did not return");
        let e = r.expect_err("an interrupted acquire fails");
        assert_eq!(e.kind, IoExceptionKind::InterruptedIOException);
        assert_eq!(e.message, None);
        assert!(!still_set, "InterruptedException clears the status");
        assert!(
            fetch_events(&handler).is_empty(),
            "no FetchEvent before the try"
        );
        // No permit was taken or given: ours is still the only one.
        downloader.semaphore.release();
        assert!(downloader.semaphore.acquire().is_ok());
        assert_eq!(downloader.semaphore.state.lock().permits, 0);
        assert!(downloader.semaphore.state.lock().queue.is_empty());
    }

    #[test]
    fn interrupt_set_before_acquire_throws_with_a_free_permit() {
        let downloader = HttpDownloader::new(0, Duration::ZERO, 1, 1.0);
        blaze_shell::thread_interrupt::interrupt_current();
        assert!(downloader.semaphore.acquire().is_err());
        assert!(!blaze_shell::thread_interrupt::is_current_interrupted());
        assert_eq!(downloader.semaphore.state.lock().permits, 1);
    }

    /// `new Semaphore(1, true)`: waiters get the permit in the order they arrived, and a caller
    /// arriving while others wait queues behind them even if the permit is free at that moment.
    #[test]
    fn waiters_get_permits_in_arrival_order() {
        let semaphore = Arc::new(Semaphore::new(1));
        assert!(semaphore.acquire().is_ok());
        let order = Arc::new(parking_lot::Mutex::new(Vec::new()));
        let mut threads = Vec::new();
        for id in 0..4 {
            let s = semaphore.clone();
            let o = order.clone();
            threads.push(std::thread::spawn(move || {
                assert!(s.acquire().is_ok());
                o.lock().push(id);
                s.release();
            }));
            // Wait until this thread has drawn its ticket before starting the next one.
            let deadline = std::time::Instant::now() + Duration::from_secs(60);
            while semaphore.state.lock().queue.len() < id + 1 {
                assert!(
                    std::time::Instant::now() < deadline,
                    "waiter {id} never queued"
                );
                std::thread::yield_now();
            }
        }
        semaphore.release();
        for t in threads {
            t.join().unwrap();
        }
        assert_eq!(*order.lock(), vec![0, 1, 2, 3]);
    }

    /// An interrupted waiter leaves the queue: the one behind it is not blocked by its ticket.
    #[test]
    fn interrupted_waiter_does_not_block_the_next_one() {
        let semaphore = Arc::new(Semaphore::new(1));
        assert!(semaphore.acquire().is_ok());
        let (tx_first, rx_first) = mpsc::channel();
        let s = semaphore.clone();
        let first = std::thread::spawn(move || {
            tx_first.send(ThreadInterrupt::current()).unwrap();
            s.acquire().is_err()
        });
        let first_thread = rx_first.recv().unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        while semaphore.state.lock().queue.len() < 1 {
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        let (tx, rx) = mpsc::channel();
        let s = semaphore.clone();
        std::thread::spawn(move || {
            let _ = tx.send(s.acquire().is_ok());
        });
        while semaphore.state.lock().queue.len() < 2 {
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        first_thread.interrupt();
        assert!(first.join().unwrap(), "the first waiter was interrupted");
        semaphore.release();
        assert!(
            rx.recv_timeout(Duration::from_secs(60))
                .expect("the second waiter got no permit")
        );
    }
}
