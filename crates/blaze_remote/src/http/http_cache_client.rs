//! Port of `lib/remote/http/HttpCacheClient.java` and of the request/response handling of its
//! Netty handlers (`AbstractHttpHandler`, `HttpDownloadHandler`, `HttpUploadHandler`,
//! `IdleTimeoutHandler`).
//!
//! Blobs (Binary large objects) are uploaded using the `PUT` method. Action cache blobs are
//! stored under the path `/ac/base16-key`. CAS (Content Addressable Storage) blobs are stored
//! under the path `/cas/base16-key`. Valid status codes for a successful upload are 200 (OK),
//! 201 (CREATED), 202 (ACCEPTED) and 204 (NO CONTENT). It's recommended to return 200 (OK) on
//! success. The other status codes are supported to be compatibility with the nginx webdav module
//! and may be removed in the future.
//!
//! Blobs are downloaded using the `GET` method at the paths they were stored at. A status code of
//! 200 should be followed by the content of the blob. The status codes 404 (NOT FOUND) and 204
//! (NO CONTENT) indicate that no cache entry exists. It's recommended to return 404 (NOT FOUND)
//! as the 204 (NO CONTENT) status code is only supported for compatibility with the nginx webdav
//! module.
//!
//! TLS is supported and enabled automatically when using HTTPS as the URI scheme.
//!
//! Uploads do not use `Expect: 100-CONTINUE` headers, as this would incur an additional roundtrip
//! for every upload and with little practical value as we would expect most uploads to be
//! accepted.
//!
//! PORT: Java runs each request through a pipeline of Netty handlers on an event loop, over a
//! `FixedChannelPool` (`--remote_max_connections` > 0) or a `SimpleChannelPool`. Here a request
//! runs on a blocking connection taken from [`ConnectionPool`] (same limit, queued acquisitions
//! served first in first out, connections kept alive and reused last-in first-out as Netty's
//! pool does). The channel is acquired on the calling thread, in call order, as Java's
//! `acquireUploadChannel` / `acquireDownloadChannel` are: an idle connection or a non-blocking
//! connect started at once; the transfer then runs on an upload's own task
//! (`tokio::task::block_in_place`) or on a download's own thread of the blocking pool, so that
//! the transfers a caller waits for together proceed at once; the response is read with the
//! downloader's HTTP stack
//! (`blaze_repo_fetch::downloader::socket_transport`). The idle timeout (`IdleTimeoutHandler`:
//! no read or write for `--remote_timeout`) is the socket's read and write timeout.
//!
//! Where the Netty plumbing went:
//! - `acquireUploadChannel` / `acquireDownloadChannel`: [`ConnectionPool::acquire`] (its
//!   [`Lease`] is `channelReady`), then [`ConnectionPool::connection`] (`notifyConnect`);
//!   `releaseUploadChannel` / `releaseDownloadChannel`: [`ConnectionPool::release`] (a
//!   connection is kept after a keep-alive response).
//! - `HttpUploadHandler.buildRequest` / `HttpDownloadHandler.buildRequest`: the request heads of
//!   `upload` and `download`; `HttpUploadHandler.buildBody`: the body loop of `exchange_upload`.
//! - `HttpDownloadHandler.succeedAndReset`, `failAndClose`, `failAndReset` and
//!   `HttpUploadHandler.failAndClose`: the outcome of `exchange_download` / `exchange_upload`
//!   with the connection kept or dropped; their `exceptionCaught` (the timeout exceptions) is the
//!   error mapping there.
//! - `uploadAfterCredentialRefresh`: the second `upload` in `upload_async`.
//! - `DownloadCommand` and `UploadCommand` are the parameters of `download` / `upload`.
//
// Java: com/google/devtools/build/lib/remote/http/HttpCacheClient.java:304 HttpCacheClient.acquireUploadChannel
// Java: com/google/devtools/build/lib/remote/http/HttpCacheClient.java:359 HttpCacheClient.releaseUploadChannel
// Java: com/google/devtools/build/lib/remote/http/HttpCacheClient.java:379 HttpCacheClient.acquireDownloadChannel
// Java: com/google/devtools/build/lib/remote/http/HttpCacheClient.java:427 HttpCacheClient.releaseDownloadChannel
// Java: com/google/devtools/build/lib/remote/http/HttpCacheClient.java:695 HttpCacheClient.uploadAfterCredentialRefresh
// Java: com/google/devtools/build/lib/remote/http/HttpUploadHandler.java:124 HttpUploadHandler.exceptionCaught
// Java: com/google/devtools/build/lib/remote/http/HttpUploadHandler.java:136 HttpUploadHandler.buildRequest
// Java: com/google/devtools/build/lib/remote/http/HttpUploadHandler.java:145 HttpUploadHandler.buildBody
// Java: com/google/devtools/build/lib/remote/http/HttpUploadHandler.java:149 HttpUploadHandler.failAndClose
// Java: com/google/devtools/build/lib/remote/http/HttpDownloadHandler.java:175 HttpDownloadHandler.exceptionCaught
// Java: com/google/devtools/build/lib/remote/http/HttpDownloadHandler.java:184 HttpDownloadHandler.buildRequest
// Java: com/google/devtools/build/lib/remote/http/HttpDownloadHandler.java:194 HttpDownloadHandler.succeedAndReset
// Java: com/google/devtools/build/lib/remote/http/HttpDownloadHandler.java:208 HttpDownloadHandler.failAndClose
// Java: com/google/devtools/build/lib/remote/http/HttpDownloadHandler.java:219 HttpDownloadHandler.failAndReset
// Java: com/google/devtools/build/lib/remote/http/AbstractHttpHandler.java:55 AbstractHttpHandler.failAndResetUserPromise
// Java: com/google/devtools/build/lib/remote/http/AbstractHttpHandler.java:114 AbstractHttpHandler.exceptionCaught
// Java: com/google/devtools/build/lib/remote/http/IdleTimeoutHandler.java:38 IdleTimeoutHandler.channelIdle
// PORT: skipped, Netty channel plumbing with no counterpart on a blocking connection (each forwards the event and fails the pending promise with ClosedChannelException, which the outcome of the exchange is here): AbstractHttpHandler.bind, AbstractHttpHandler.connect, AbstractHttpHandler.disconnect, AbstractHttpHandler.close, AbstractHttpHandler.deregister, AbstractHttpHandler.read, AbstractHttpHandler.flush, AbstractHttpHandler.channelInactive, AbstractHttpHandler.handlerRemoved, AbstractHttpHandler.channelUnregistered, HttpCacheClient.isChannelPipelineEmpty
// PORT: skipped, handler and command objects: the client's fields and the method parameters hold their state: AbstractHttpHandler.<init>, HttpUploadHandler.<init>, HttpDownloadHandler.<init>, IdleTimeoutHandler.<init>, DownloadCommand.<init>, DownloadCommand.uri, DownloadCommand.casDownload, DownloadCommand.digest, DownloadCommand.out, DownloadCommand.offset, UploadCommand.<init>, UploadCommand.uri, UploadCommand.casUpload, UploadCommand.hash, UploadCommand.data, UploadCommand.contentLength
// PORT: skipped, the response is kept as its status and headers on the exception (`HttpException.status`, `headers`): HttpException.response

use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use blaze_repo_fetch::downloader::socket_transport::{
    BodyFraming, BodyStream, ResponseHead, body_framing, flush_retrying_interrupted_system_calls,
    read_response_head,
};
use blaze_repo_fetch::downloader::streams::InputStream;
use blaze_repo_fetch::errors::{IoException, IoExceptionKind};
use blaze_repo_fetch::uri::JavaUri;
use futures::channel::oneshot;
use indexmap::IndexSet;
use parking_lot::Mutex;
use prost::Message;
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_rustls::rustls::{ClientConfig, ClientConnection, StreamOwned};

use super::{
    ClosedChannelException, DownloadTimeoutException, HttpException, UploadTimeoutException,
};
use crate::authandtls::Credentials;
use crate::common::cache_not_found_exception::CacheNotFoundException;
use crate::common::errors;
use crate::common::remote_action_execution_context::RemoteActionExecutionContext;
use crate::common::remote_cache_client::{
    ActionKey, Blob, MissingDigestsFinder, RemoteCacheClient,
};
use crate::reapi::{
    ActionCacheUpdateCapabilities, ActionResult, CacheCapabilities, Digest, ServerCapabilities,
    symlink_absolute_path_strategy,
};
use crate::remote_retrier::RemoteRetrier;
use crate::util::async_task_cache::AsyncTaskCacheNoResult;
use crate::util::digest_util::DigestUtil;
use crate::util::utils;

// Java: com/google/devtools/build/lib/remote/http/HttpCacheClient.java:127 HttpCacheClient.AC_PREFIX
pub const AC_PREFIX: &str = "ac/";
// Java: com/google/devtools/build/lib/remote/http/HttpCacheClient.java:128 HttpCacheClient.CAS_PREFIX
pub const CAS_PREFIX: &str = "cas/";

/// `HttpDownloadHandler.ACCEPT_ENCODING`: gzip, deflate, snappy and zstd (`Zstd.isAvailable()`
/// in the oracle: its request heads carry `accept-encoding: gzip,deflate,snappy,zstd`).
// Java: com/google/devtools/build/lib/remote/http/HttpDownloadHandler.java:243 HttpDownloadHandler.getAcceptEncoding
const ACCEPT_ENCODING: &str = "gzip,deflate,snappy,zstd";

/// `HttpObjectAggregator(10 * 1024)` of the upload pipeline: the most of an upload response's
/// body that is read.
const MAX_UPLOAD_RESPONSE_CONTENT: usize = 10 * 1024;

/// Where the connections go: the URI's host and port, or a Unix domain socket
/// (`--remote_proxy=unix:<path>`).
#[derive(Debug, Clone)]
pub enum CacheAddress {
    Inet { host: String, port: u16 },
    DomainSocket(PathBuf),
}

/// A connection of the pool.
enum Stream {
    Tcp(TcpStream),
    Unix(UnixStream),
    TlsTcp(Box<StreamOwned<ClientConnection, TcpStream>>),
    TlsUnix(Box<StreamOwned<ClientConnection, UnixStream>>),
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Stream::Tcp(s) => s.read(buf),
            Stream::Unix(s) => s.read(buf),
            Stream::TlsTcp(s) => tls_read(s, buf),
            Stream::TlsUnix(s) => tls_read(s, buf),
        }
    }
}

/// Reads plaintext without first flushing the records rustls still has to send (which
/// `StreamOwned::read` does, in a blocking write): after an answer that came before the body was
/// written, those records wait for a server that may not read them, and the response must still
/// be read. Netty's `SslHandler` decodes inbound records independently of its pending writes.
/// (Review 2026-11-19 round 9, S3.)
// Java: io/netty/handler/ssl/SslHandler.java SslHandler.decode
fn tls_read<S: Read + Write>(
    s: &mut StreamOwned<ClientConnection, S>,
    buf: &mut [u8],
) -> io::Result<usize> {
    if s.conn.is_handshaking() {
        return s.read(buf);
    }
    loop {
        match s.conn.reader().read(buf) {
            Ok(n) => return Ok(n),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
            Err(e) => return Err(e),
        }
        // More input is needed: read records (the socket's read timeout applies).
        let n = s.conn.read_tls(&mut s.sock)?;
        s.conn
            .process_new_packets()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        if n == 0 {
            // End of stream: the reader now reports a clean close (0) or `UnexpectedEof`.
            return s.conn.reader().read(buf);
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Stream::Tcp(s) => s.write(buf),
            Stream::Unix(s) => s.write(buf),
            Stream::TlsTcp(s) => s.write(buf),
            Stream::TlsUnix(s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Stream::Tcp(s) => s.flush(),
            Stream::Unix(s) => s.flush(),
            Stream::TlsTcp(s) => s.flush(),
            Stream::TlsUnix(s) => s.flush(),
        }
    }
}

/// A connection of the pool: its reader, and what its channel's outbound buffer still holds
/// (Netty writes it as the socket takes it, also while the channel is idle in the pool: the
/// rest of a body after an early answer).
struct Connection {
    reader: BufReader<Stream>,
    pending: Option<OutboundBuffer>,
}

impl Connection {
    fn new(reader: BufReader<Stream>) -> Connection {
        Connection {
            reader,
            pending: None,
        }
    }
}

impl std::ops::Deref for Connection {
    type Target = BufReader<Stream>;
    fn deref(&self) -> &BufReader<Stream> {
        &self.reader
    }
}

impl std::ops::DerefMut for Connection {
    fn deref_mut(&mut self) -> &mut BufReader<Stream> {
        &mut self.reader
    }
}

impl Read for Connection {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.reader.read(buf)
    }
}

impl BufRead for Connection {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        self.reader.fill_buf()
    }
    fn consume(&mut self, amount: usize) {
        self.reader.consume(amount)
    }
}

/// `ChannelHealthChecker.ACTIVE` on an idle connection: `channel.isActive()`, an open and
/// connected socket. An idle Netty channel keeps reading on its event loop: what the server
/// sends unasked goes through the empty pipeline and is dropped (`TailContext` discards it), and
/// only an end of stream or an error closes the channel. So the bytes that can be read now
/// (through TLS when the connection has it) are read and dropped here, and the connection is
/// refused only when the stream has ended or failed.
// Java: io/netty/channel/pool/ChannelHealthChecker.java ChannelHealthChecker.ACTIVE
// Java: io/netty/channel/socket/nio/NioSocketChannel.java NioSocketChannel.isActive
fn is_open(connection: &mut Connection) -> bool {
    fn set_nonblocking(stream: &Stream, nonblocking: bool) -> io::Result<()> {
        match stream {
            Stream::Tcp(s) => s.set_nonblocking(nonblocking),
            Stream::TlsTcp(s) => s.get_ref().set_nonblocking(nonblocking),
            Stream::Unix(s) => s.set_nonblocking(nonblocking),
            Stream::TlsUnix(s) => s.get_ref().set_nonblocking(nonblocking),
        }
    }
    if let Some(mut pending) = connection.pending.take() {
        // OP_WRITE on the idle channel: what the socket takes now goes out.
        match with_upload_channel(connection.reader.get_mut(), |channel| {
            pending.flush(channel)
        }) {
            Ok(_) => {}
            Err(_) => return false,
        }
        if !pending.is_empty() {
            connection.pending = Some(pending);
        }
    }
    if set_nonblocking(connection.get_ref(), true).is_err() {
        return false;
    }
    let mut scratch = [0u8; 8192];
    let open = loop {
        match connection.read(&mut scratch) {
            // End of stream: the channel is closed.
            Ok(0) => break false,
            // Unasked bytes: dropped.
            Ok(_) => continue,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => break true,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break false,
        }
    };
    set_nonblocking(connection.get_ref(), false).is_ok() && open
}

/// Where new connections go and how they are set up: `Bootstrap.remoteAddress`,
/// `CONNECT_TIMEOUT_MILLIS = 1000 * timeoutSeconds`, and the `ssl-handler` the pool handler's
/// `channelCreated` adds.
// Java: com/google/devtools/build/lib/remote/http/HttpCacheClient.java:261 HttpCacheClient.<init>
// Java: com/google/devtools/build/lib/remote/http/HttpCacheClient.java:277 HttpCacheClient.<init>
struct Connector {
    address: CacheAddress,
    tls: Option<Arc<ClientConfig>>,
    /// `sslCtx.newEngine(alloc, hostname, port)`'s host.
    tls_host: String,
    /// `timeoutSeconds`: the connect timeout and the idle timeout (`None` for 0).
    timeout_seconds: i32,
    /// The address `new InetSocketAddress(host, port)` resolved in the constructor; `None` when
    /// the host did not resolve then (an unresolved `InetSocketAddress`, which Netty's
    /// `Bootstrap` resolves at every connect) or for a domain socket.
    resolved: Option<SocketAddr>,
}

/// The address a connect went to, as `SocketAddress.toString()` prints it in Netty's messages.
enum RemoteAddress {
    /// `InetSocketAddress`: `<host>/<address>:<port>`.
    Inet { host: String, address: SocketAddr },
    /// `DomainSocketAddress`: the socket's path.
    Unix(PathBuf),
}

impl RemoteAddress {
    fn java_string(&self) -> String {
        match self {
            RemoteAddress::Inet { host, address } => format!("{host}/{address}"),
            RemoteAddress::Unix(path) => path.display().to_string(),
        }
    }
}

/// A connect that has been started: the socket is non-blocking and its connection request has
/// been sent (`Bootstrap.connect()` has returned its future; the channel becomes active, or
/// the connect fails or times out, later on the event loop).
struct StartedConnect {
    socket: socket2::Socket,
    remote: RemoteAddress,
    started: Instant,
}

/// `InetAddress.getByName(host)`: the host's first address, IPv4 addresses before IPv6 ones (the
/// JDK's default `java.net.preferIPv6Addresses=false`); `UnknownHostException` when it does not
/// resolve.
fn resolve_inet(host: &str, port: u16) -> io::Result<SocketAddr> {
    let addresses: Vec<SocketAddr> = (host, port)
        .to_socket_addrs()
        .map_err(|e| unknown_host(host, &e))?
        .collect();
    addresses
        .iter()
        .find(|a| a.is_ipv4())
        .or_else(|| addresses.first())
        .copied()
        .ok_or_else(|| unknown_host(host, &io::Error::other("Name or service not known")))
}

impl Connector {
    /// `new InetSocketAddress(uri.getHost(), uri.getPort())` in `HttpCacheClient`'s constructor:
    /// the host is resolved once, here; a host that does not resolve leaves the address
    /// unresolved (no error), and each connect then resolves it (`Bootstrap.resolveAndConnect`
    /// with Netty's default resolver, `InetAddress.getByName`).
    // Java: com/google/devtools/build/lib/remote/http/HttpCacheClient.java:253 HttpCacheClient.<init>
    fn new(
        address: CacheAddress,
        tls: Option<Arc<ClientConfig>>,
        tls_host: String,
        timeout_seconds: i32,
    ) -> Connector {
        let resolved = match &address {
            CacheAddress::Inet { host, port } => resolve_inet(host, *port).ok(),
            CacheAddress::DomainSocket(_) => None,
        };
        Connector {
            address,
            tls,
            tls_host,
            timeout_seconds,
            resolved,
        }
    }

    fn idle_timeout(&self) -> Option<Duration> {
        (self.timeout_seconds > 0).then(|| Duration::from_secs(self.timeout_seconds as u64))
    }

    /// `Bootstrap.connect()`: resolves the address and starts the connect without waiting for
    /// it. A connect that fails at once fails here (the acquisition's future fails).
    // Java: io/netty/channel/pool/SimpleChannelPool.java SimpleChannelPool.connectChannel
    fn start(&self) -> io::Result<StartedConnect> {
        use socket2::{Domain, Protocol, SockAddr, Socket, Type};
        let in_progress = |e: &io::Error| {
            matches!(
                e.raw_os_error(),
                Some(libc::EINPROGRESS) | Some(libc::EAGAIN)
            )
        };
        match &self.address {
            CacheAddress::Inet { host, port } => {
                // The address resolved in the constructor, else (an unresolved address) the
                // resolution of this connect.
                // Java: io/netty/bootstrap/Bootstrap.java Bootstrap.doResolveAndConnect0
                let address = match self.resolved {
                    Some(address) => address,
                    None => resolve_inet(host, *port)?,
                };
                let socket = Socket::new(
                    Domain::for_address(address),
                    Type::STREAM,
                    Some(Protocol::TCP),
                )?;
                socket.set_nonblocking(true)?;
                match socket.connect(&address.into()) {
                    Ok(()) => {}
                    Err(e) if in_progress(&e) => {}
                    Err(e) => return Err(connect_exception(&e, host, &address)),
                }
                Ok(StartedConnect {
                    socket,
                    remote: RemoteAddress::Inet {
                        host: host.clone(),
                        address,
                    },
                    started: Instant::now(),
                })
            }
            CacheAddress::DomainSocket(path) => {
                let socket = Socket::new(Domain::UNIX, Type::STREAM, None)?;
                socket.set_nonblocking(true)?;
                match socket.connect(&SockAddr::unix(path)?) {
                    Ok(()) => {}
                    Err(e) if in_progress(&e) => {}
                    Err(e) => return Err(unix_connect_exception(&e, path)),
                }
                Ok(StartedConnect {
                    socket,
                    remote: RemoteAddress::Unix(path.clone()),
                    started: Instant::now(),
                })
            }
        }
    }

    /// Waits for a started connect (`notifyConnect`), within `CONNECT_TIMEOUT_MILLIS` of its
    /// start, and sets the connection up: the idle timeout, and TLS (`channelCreated`).
    // Java: io/netty/channel/nio/AbstractNioChannel.java AbstractNioChannel.AbstractNioUnsafe.connect
    // Java: io/netty/channel/nio/AbstractNioChannel.java AbstractNioChannel.AbstractNioUnsafe.finishConnect
    fn finish(&self, started: StartedConnect) -> io::Result<Connection> {
        use std::os::fd::AsRawFd;
        let StartedConnect {
            socket,
            remote,
            started,
        } = started;
        let deadline = self.idle_timeout().map(|t| started + t);
        let revents = poll_fd(socket.as_raw_fd(), libc::POLLOUT, remaining(deadline))?;
        if revents == 0 {
            // ConnectTimeoutException("connection timed out after " + connectTimeoutMillis +
            // " ms: " + remoteAddress)
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                errors::JavaException {
                    class_name: "io.netty.channel.ConnectTimeoutException",
                    message: Some(format!(
                        "connection timed out after {} ms: {}",
                        1000 * self.timeout_seconds,
                        remote.java_string()
                    )),
                },
            ));
        }
        if let Some(e) = socket.take_error()? {
            return Err(match &remote {
                RemoteAddress::Inet { host, address } => connect_exception(&e, host, address),
                RemoteAddress::Unix(path) => unix_connect_exception(&e, path),
            });
        }
        socket.set_nonblocking(false)?;
        let stream = match remote {
            RemoteAddress::Inet { .. } => {
                let tcp: TcpStream = socket.into();
                tcp.set_read_timeout(self.idle_timeout())?;
                tcp.set_write_timeout(self.idle_timeout())?;
                let _ = tcp.set_nodelay(true);
                match &self.tls {
                    Some(tls) => Stream::TlsTcp(Box::new(StreamOwned::new(
                        client_connection(tls, &self.tls_host)?,
                        tcp,
                    ))),
                    None => Stream::Tcp(tcp),
                }
            }
            RemoteAddress::Unix(_) => {
                let unix: UnixStream = socket.into();
                unix.set_read_timeout(self.idle_timeout())?;
                unix.set_write_timeout(self.idle_timeout())?;
                match &self.tls {
                    Some(tls) => Stream::TlsUnix(Box::new(StreamOwned::new(
                        client_connection(tls, &self.tls_host)?,
                        unix,
                    ))),
                    None => Stream::Unix(unix),
                }
            }
        };
        Ok(Connection::new(BufReader::new(stream)))
    }
}

/// What an acquisition got: an idle connection, or a connect it started.
enum Acquired {
    Idle(Connection),
    Connecting(io::Result<StartedConnect>),
}

/// The channel pool: at most `max` connections in use when `max` is set (`FixedChannelPool`;
/// further acquisitions queue, first in first out, and each release hands its slot to the
/// oldest), idle connections kept for reuse, the most recently released first
/// (`SimpleChannelPool`'s `lastRecentUsed`).
///
/// An acquisition takes its place on the calling thread, in call order, and never blocks it:
/// it takes an idle connection or starts a connect at once, or queues (`acquire0`); the
/// connect is completed by whoever waits for the [`Lease`].
// Java: io/netty/channel/pool/FixedChannelPool.java FixedChannelPool.acquire0
// Java: io/netty/channel/pool/FixedChannelPool.java FixedChannelPool.runTaskQueue
// Java: io/netty/channel/pool/SimpleChannelPool.java SimpleChannelPool.acquireHealthyFromPoolOrNew
struct ConnectionPool {
    state: Mutex<PoolState>,
    max: Option<usize>,
    connector: Connector,
}

struct PoolState {
    idle: Vec<Connection>,
    in_use: usize,
    closed: bool,
    /// `pendingAcquireQueue`.
    pending: VecDeque<oneshot::Sender<io::Result<Acquired>>>,
}

/// The most recently released idle connection that is still open (`pollChannel`, then
/// `ChannelHealthChecker.ACTIVE`: a connection the server closed is not reused).
fn take_healthy(idle: &mut Vec<Connection>) -> Option<Connection> {
    while let Some(mut connection) = idle.pop() {
        if is_open(&mut connection) {
            return Some(connection);
        }
    }
    None
}

impl ConnectionPool {
    fn new(max: Option<usize>, connector: Connector) -> ConnectionPool {
        ConnectionPool {
            state: Mutex::new(PoolState {
                idle: Vec::new(),
                in_use: 0,
                closed: false,
                pending: VecDeque::new(),
            }),
            max,
            connector,
        }
    }

    /// `channelPool.acquire()`: a slot and an idle connection or a started connect now, or a
    /// place in the queue.
    fn acquire(self: &Arc<Self>) -> Lease {
        let idle = {
            let mut state = self.state.lock();
            // FixedChannelPool.acquire0 after close: IllegalStateException("FixedChannelPool
            // was closed"). The unlimited pool (`SimpleChannelPool`) has no closed state: an
            // acquisition after `close()` polls the (empty) idle deque and connects anew, which
            // Netty's event loop group accepts while `shutdownGracefully()` is in its quiet
            // period.
            // PORT: after the quiet period (2 s without tasks, at most 15 s) Java's group has
            // terminated and the registration of the new channel fails with
            // RejectedExecutionException("event executor terminated"); the port has no event
            // loop to terminate, so the connect goes on.
            // Java: io/netty/channel/pool/SimpleChannelPool.java SimpleChannelPool.acquireHealthyFromPoolOrNew
            if state.closed && self.max.is_some() {
                return Lease::granted(
                    None,
                    Err(errors::io_exception("FixedChannelPool was closed")),
                );
            }
            if self.max.is_some_and(|max| state.in_use >= max) {
                let (sender, receiver) = oneshot::channel();
                state.pending.push_back(sender);
                return Lease {
                    pool: Some(self.clone()),
                    state: LeaseState::Waiting(receiver),
                };
            }
            state.in_use += 1;
            take_healthy(&mut state.idle)
        };
        let acquired = match idle {
            Some(connection) => Acquired::Idle(connection),
            None => Acquired::Connecting(self.connector.start()),
        };
        Lease::granted(Some(self.clone()), Ok(acquired))
    }

    /// The connection of an acquisition, once its connect has completed; a failed connect gives
    /// the slot back (`AcquireListener`: `decrementAndRunTaskQueue`).
    fn connection(&self, acquired: Acquired) -> io::Result<Connection> {
        let result = match acquired {
            Acquired::Idle(connection) => return Ok(connection),
            Acquired::Connecting(started) => started.and_then(|s| self.connector.finish(s)),
        };
        if result.is_err() {
            self.release(None);
        }
        result
    }

    /// Gives an acquisition nobody used back.
    fn give_back(&self, acquired: Acquired) {
        match acquired {
            Acquired::Idle(connection) => self.release(Some(connection)),
            Acquired::Connecting(_) => self.release(None),
        }
    }

    /// Gives the slot back, with the connection when it can carry another request, and hands
    /// slots to the queued acquisitions (`decrementAndRunTaskQueue`).
    // Java: io/netty/channel/pool/FixedChannelPool.java FixedChannelPool.decrementAndRunTaskQueue
    fn release(&self, connection: Option<Connection>) {
        let grants = {
            let mut state = self.state.lock();
            state.in_use -= 1;
            // `FixedChannelPool.release` after close closes the channel; `SimpleChannelPool`
            // offers it back to its deque, closed or not.
            if let Some(connection) = connection
                && (!state.closed || self.max.is_none())
            {
                state.idle.push(connection);
            }
            let mut grants = Vec::new();
            while !state.closed && self.max.is_none_or(|max| state.in_use < max) {
                let Some(sender) = state.pending.pop_front() else {
                    break;
                };
                if sender.is_canceled() {
                    continue;
                }
                state.in_use += 1;
                let idle = take_healthy(&mut state.idle);
                grants.push((sender, idle));
            }
            grants
        };
        for (sender, idle) in grants {
            let acquired = match idle {
                Some(connection) => Acquired::Idle(connection),
                None => Acquired::Connecting(self.connector.start()),
            };
            if let Err(Ok(acquired)) = sender.send(Ok(acquired)) {
                // The acquisition went away meanwhile.
                self.give_back(acquired);
            }
        }
    }

    /// `channelPool.close()`: closes the idle connections and fails the queued acquisitions
    /// with `ClosedChannelException` (`FixedChannelPool.close0`).
    fn close(&self) {
        let pending = {
            let mut state = self.state.lock();
            state.closed = true;
            state.idle.clear();
            std::mem::take(&mut state.pending)
        };
        for sender in pending {
            let _ = sender.send(Err(ClosedChannelException.into()));
        }
    }
}

/// The future of an acquisition (`acquireUploadChannel` / `acquireDownloadChannel`'s
/// `channelReady`). It completes on a later poll, never on the one that finds it granted: Java
/// completes it on the channel's event loop, after the caller's thread has gone on.
struct Lease {
    pool: Option<Arc<ConnectionPool>>,
    state: LeaseState,
}

enum LeaseState {
    Granted {
        acquired: Option<io::Result<Acquired>>,
        yielded: bool,
    },
    Waiting(oneshot::Receiver<io::Result<Acquired>>),
}

impl Lease {
    fn granted(pool: Option<Arc<ConnectionPool>>, acquired: io::Result<Acquired>) -> Lease {
        Lease {
            pool,
            state: LeaseState::Granted {
                acquired: Some(acquired),
                yielded: false,
            },
        }
    }
}

impl std::future::Future for Lease {
    type Output = io::Result<Acquired>;

    fn poll(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<io::Result<Acquired>> {
        use std::task::Poll;
        match &mut self.state {
            LeaseState::Granted { acquired, yielded } => {
                if !*yielded {
                    *yielded = true;
                    cx.waker().wake_by_ref();
                    return Poll::Pending;
                }
                Poll::Ready(acquired.take().expect("a lease is completed once"))
            }
            LeaseState::Waiting(receiver) => match std::pin::Pin::new(receiver).poll(cx) {
                Poll::Pending => Poll::Pending,
                Poll::Ready(Ok(acquired)) => {
                    self.state = LeaseState::Granted {
                        acquired: None,
                        yielded: true,
                    };
                    Poll::Ready(acquired)
                }
                Poll::Ready(Err(_canceled)) => Poll::Ready(Err(ClosedChannelException.into())),
            },
        }
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let Some(pool) = &self.pool else {
            return;
        };
        match &mut self.state {
            LeaseState::Granted { acquired, .. } => {
                if let Some(Ok(acquired)) = acquired.take() {
                    pool.give_back(acquired);
                }
            }
            LeaseState::Waiting(receiver) => {
                receiver.close();
                if let Ok(Some(Ok(acquired))) = receiver.try_recv() {
                    pool.give_back(acquired);
                }
            }
        }
    }
}

/// Implementation of [`RemoteCacheClient`] that can talk to a HTTP/1.1 backend.
// Java: com/google/devtools/build/lib/remote/http/HttpCacheClient.java:124 HttpCacheClient
pub struct HttpCacheClient {
    uri: JavaUri,
    timeout_seconds: i32,
    use_tls: bool,
    verify_downloads: bool,
    digest_util: DigestUtil,
    retrier: Arc<RemoteRetrier>,
    pool: Arc<ConnectionPool>,
    is_closed: AtomicBool,
    /// `creds` (guarded by `credentialsLock`).
    creds: Option<Arc<dyn Credentials>>,
    /// `lastRefreshTime`, in milliseconds since the epoch (guarded by `credentialsLock`).
    last_refresh_time: Mutex<i64>,
    cas_upload_cache: AsyncTaskCacheNoResult<Digest>,
    /// What the handlers' `write` reads to build a request, shared with the download threads.
    request_headers: Arc<RequestHeaders>,
}

/// The parts of the client a request head is built from (`AbstractHttpHandler`'s `credentials`,
/// `extraHttpHeaders` and `uri`, and `USER_AGENT_VALUE`), owned so that a download's thread
/// builds its request once its channel is ready, as `HttpDownloadHandler.write` does.
struct RequestHeaders {
    uri: JavaUri,
    creds: Option<Arc<dyn Credentials>>,
    extra_http_headers: Vec<(String, String)>,
    /// `AbstractHttpHandler.USER_AGENT_VALUE`: `"bazel/" + BlazeVersionInfo.getVersion()`.
    user_agent: String,
}

impl RequestHeaders {
    /// The request head of a `DownloadCommand` (`HttpDownloadHandler.write`: built when the
    /// channel is ready, so the credentials are read then).
    // Java: com/google/devtools/build/lib/remote/http/HttpDownloadHandler.java:149 HttpDownloadHandler.write
    fn download_request(&self, path: &str) -> io::Result<Vec<u8>> {
        let mut headers: Vec<(String, String)> = Vec::new();
        // buildRequest(path, constructHost(uri))
        set_header(&mut headers, "host", &construct_host(&self.uri));
        set_header(&mut headers, "connection", "keep-alive");
        set_header(&mut headers, "accept", "*/*");
        set_header(&mut headers, "accept-encoding", ACCEPT_ENCODING);
        self.add_credential_headers(&mut headers)?;
        self.add_extra_remote_headers(&mut headers);
        self.add_user_agent_header(&mut headers);
        Ok(request_head("GET", path, &headers))
    }

    /// The request head of an `UploadCommand` (`HttpUploadHandler.write`: built when the channel
    /// is ready, so the credentials are read then).
    // Java: com/google/devtools/build/lib/remote/http/HttpUploadHandler.java:89 HttpUploadHandler.write
    fn upload_request(&self, path: &str, length: i64) -> io::Result<Vec<u8>> {
        let mut headers: Vec<(String, String)> = Vec::new();
        // buildRequest(path, constructHost(uri), contentLength)
        set_header(&mut headers, "host", &construct_host(&self.uri));
        set_header(&mut headers, "accept", "*/*");
        set_header(&mut headers, "content-length", &length.to_string());
        set_header(&mut headers, "connection", "keep-alive");
        self.add_credential_headers(&mut headers)?;
        self.add_extra_remote_headers(&mut headers);
        self.add_user_agent_header(&mut headers);
        Ok(request_head("PUT", path, &headers))
    }

    /// `addCredentialHeaders(request, uri)`.
    // Java: com/google/devtools/build/lib/remote/http/AbstractHttpHandler.java:63 AbstractHttpHandler.addCredentialHeaders
    fn add_credential_headers(&self, headers: &mut Vec<(String, String)>) -> io::Result<()> {
        if let Some(user_info) = self.uri.get_user_info() {
            use base64::Engine as _;
            // BaseEncoding.base64Url(), with padding.
            let value = base64::engine::general_purpose::URL_SAFE.encode(user_info.as_bytes());
            set_header(headers, "authorization", &format!("Basic {value}"));
            return Ok(());
        }
        // `credentials == null || !credentials.hasRequestMetadata()`: every port of a
        // `Credentials` has request metadata.
        let Some(creds) = &self.creds else {
            return Ok(());
        };
        let auth_headers = creds
            .get_request_metadata(&self.uri)
            .map_err(|e| io_from_repo_fetch(&e))?;
        for (name, values) in auth_headers {
            for value in values {
                headers.push((name.clone(), value));
            }
        }
        Ok(())
    }

    // Java: com/google/devtools/build/lib/remote/http/AbstractHttpHandler.java:85 AbstractHttpHandler.addExtraRemoteHeaders
    fn add_extra_remote_headers(&self, headers: &mut Vec<(String, String)>) {
        for (name, value) in &self.extra_http_headers {
            headers.push((name.clone(), value.clone()));
        }
    }

    // Java: com/google/devtools/build/lib/remote/http/AbstractHttpHandler.java:91 AbstractHttpHandler.addUserAgentHeader
    fn add_user_agent_header(&self, headers: &mut Vec<(String, String)>) {
        set_header(headers, "user-agent", &self.user_agent);
    }
}

impl HttpCacheClient {
    /// `HttpCacheClient.create(uri, ...)` (an internet address) and
    /// `HttpCacheClient.create(domainSocketAddress, uri, ...)` (`domain_socket`).
    ///
    /// `tls` is the configuration `createSSLContext` stands for
    /// (`google_auth_utils::http_cache_tls_config`), required for an `https` URI.
    /// `tool_version` is `BlazeVersionInfo.instance().getVersion()`.
    // Java: com/google/devtools/build/lib/remote/http/HttpCacheClient.java:154 HttpCacheClient.create
    // Java: com/google/devtools/build/lib/remote/http/HttpCacheClient.java:180 HttpCacheClient.create
    // Java: com/google/devtools/build/lib/remote/http/HttpCacheClient.java:226 HttpCacheClient.<init>
    #[allow(clippy::too_many_arguments)]
    pub fn create(
        domain_socket: Option<PathBuf>,
        uri: JavaUri,
        timeout_seconds: i32,
        remote_max_connections: i32,
        verify_downloads: bool,
        extra_http_headers: Vec<(String, String)>,
        digest_util: DigestUtil,
        retrier: Arc<RemoteRetrier>,
        creds: Option<Arc<dyn Credentials>>,
        tls: Option<Arc<ClientConfig>>,
        tool_version: &str,
    ) -> io::Result<HttpCacheClient> {
        let use_tls = uri.get_scheme() == Some("https");
        let mut uri = uri;
        if uri.get_port() == -1 {
            let port = if use_tls { 443 } else { 80 };
            uri = JavaUri::from_components(
                uri.get_scheme(),
                uri.get_user_info().as_deref(),
                uri.get_host(),
                port,
                uri.get_path().as_deref(),
                uri.get_query().as_deref(),
                uri.get_fragment().as_deref(),
            )
            .map_err(|e| errors::io_exception(e.to_string()))?;
        }
        let address = match domain_socket {
            Some(path) => CacheAddress::DomainSocket(path),
            None => CacheAddress::Inet {
                // `new InetSocketAddress(uri.getHost(), uri.getPort())`
                host: uri.get_host().unwrap_or_default().to_string(),
                port: uri.get_port() as u16,
            },
        };
        if use_tls && tls.is_none() {
            panic!("IllegalStateException: an https remote cache needs its TLS configuration");
        }
        let max = (remote_max_connections > 0).then_some(remote_max_connections as usize);
        let tls_host = host_for_tls(&uri);
        let request_headers = Arc::new(RequestHeaders {
            uri: uri.clone(),
            creds: creds.clone(),
            extra_http_headers,
            user_agent: user_agent_value(tool_version),
        });
        Ok(HttpCacheClient {
            uri,
            timeout_seconds,
            use_tls,
            verify_downloads,
            digest_util,
            retrier,
            pool: Arc::new(ConnectionPool::new(
                max,
                Connector::new(
                    address,
                    if use_tls { tls } else { None },
                    tls_host,
                    timeout_seconds,
                ),
            )),
            is_closed: AtomicBool::new(false),
            creds,
            last_refresh_time: Mutex::new(0),
            request_headers,
            cas_upload_cache: AsyncTaskCacheNoResult::create(),
        })
    }

    /// The idle timeout (`IdleTimeoutHandler(timeoutSeconds, ...)`; 0 disables it).
    fn idle_timeout(&self) -> Option<Duration> {
        (self.timeout_seconds > 0).then(|| Duration::from_secs(self.timeout_seconds as u64))
    }

    /// `downloadBlob` / `downloadActionResult`'s `get(digest, out, casBytesDownloaded)`: one
    /// download attempt with its refresh of expired credentials. `lease` is the channel the
    /// caller acquired (`acquireDownloadChannel()`, on the calling thread).
    // Java: com/google/devtools/build/lib/remote/http/HttpCacheClient.java:479 HttpCacheClient.get
    async fn get(
        &self,
        lease: Lease,
        digest: &Digest,
        out: &mut (dyn Write + Send),
        cas_bytes_downloaded: Option<&AtomicI64>,
    ) -> io::Result<()> {
        let data_written = AtomicBool::new(false);
        let offset = cas_bytes_downloaded.map_or(0, |c| c.load(Ordering::SeqCst));
        let mut wrapped_out = CountingOut {
            out,
            data_written: &data_written,
            cas_bytes_downloaded,
        };
        let cas_download = cas_bytes_downloaded.is_some();
        match self
            .download(lease, digest, cas_download, &mut wrapped_out, offset)
            .await
        {
            Ok(()) => Ok(()),
            Err(cause) => {
                let Some(http_exception) = errors::downcast_ref::<HttpException>(&cause) else {
                    return Err(cause);
                };
                if !data_written.load(Ordering::SeqCst) && self.auth_token_expired(http_exception) {
                    // The error is due to an auth token having expired. Let's try again.
                    match blocking(|| self.refresh_credentials()) {
                        Ok(()) => {
                            return self
                                .get_after_credential_refresh(
                                    digest,
                                    cas_download,
                                    &mut wrapped_out,
                                    offset,
                                )
                                .await;
                        }
                        // cause.addSuppressed(e): the cause is what fails. (Java also catches a
                        // RuntimeException of refreshCredentials, logged as "Unexpected
                        // exception"; `Credentials::refresh` has no unchecked errors.)
                        Err(_suppressed) => return Err(cause),
                    }
                } else if cache_miss(http_exception.status) {
                    return Err(CacheNotFoundException::new(digest.clone()).into());
                }
                Err(cause)
            }
        }
    }

    /// The download again after a refresh; its channel is acquired when it runs.
    // Java: com/google/devtools/build/lib/remote/http/HttpCacheClient.java:570 HttpCacheClient.getAfterCredentialRefresh
    async fn get_after_credential_refresh(
        &self,
        digest: &Digest,
        cas_download: bool,
        out: &mut (dyn Write + Send),
        offset: i64,
    ) -> io::Result<()> {
        let lease = self.pool.acquire();
        match self
            .download(lease, digest, cas_download, out, offset)
            .await
        {
            Ok(()) => Ok(()),
            Err(cause) => {
                if let Some(http_exception) = errors::downcast_ref::<HttpException>(&cause)
                    && cache_miss(http_exception.status)
                {
                    return Err(CacheNotFoundException::new(digest.clone()).into());
                }
                Err(cause)
            }
        }
    }

    /// One `DownloadCommand` on a pooled connection: the acquired channel,
    /// `HttpDownloadHandler.write` and `channelRead0`, `releaseDownloadChannel`.
    ///
    /// The transfer runs on a thread of its own, as each download has its own channel on an
    /// event loop in Java, so that the downloads a caller waits for together proceed at once;
    /// what arrives is written to `out` here, by the caller's task.
    // Java: com/google/devtools/build/lib/remote/http/HttpDownloadHandler.java:149 HttpDownloadHandler.write
    // Java: com/google/devtools/build/lib/remote/http/HttpDownloadHandler.java:70 HttpDownloadHandler.channelRead0
    async fn download(
        &self,
        lease: Lease,
        digest: &Digest,
        cas_download: bool,
        out: &mut (dyn Write + Send),
        offset: i64,
    ) -> io::Result<()> {
        let acquired = lease.await?;
        let path = construct_path(&self.uri, &digest.hash, cas_download);
        let request_headers = self.request_headers.clone();
        let pool = self.pool.clone();
        let (sender, mut receiver) = tokio::sync::mpsc::channel::<Vec<u8>>(4);
        let transfer = on_blocking_thread(move || {
            let connection = pool.connection(acquired)?;
            // `HttpDownloadHandler.write`: the request (with the credentials of this moment) is
            // built once the channel is ready.
            let request = match request_headers.download_request(&path) {
                Ok(request) => request,
                Err(e) => {
                    // An exception thrown by the handler's `write` fails the promise; the
                    // channel stays open and goes back to the pool.
                    pool.release(Some(connection));
                    return Err(e);
                }
            };
            let mut state = DownloadState {
                path,
                bytes_received: 0,
                content_length: -1,
            };
            let mut sink = ChunkSink(sender);
            let (kept, result) =
                Self::exchange_download(connection, &request, &mut sink, offset, &mut state);
            pool.release(kept);
            result
        });
        let mut write_error: Option<io::Error> = None;
        while let Some(chunk) = receiver.recv().await {
            if let Err(e) = out.write_all(&chunk) {
                // An exception in `channelRead0` (the output stream's): `failAndClose`.
                write_error = Some(e);
                break;
            }
        }
        drop(receiver);
        let result = transfer.await;
        match write_error {
            Some(e) => Err(e),
            None => result,
        }
    }

    /// Writes the request and reads the response; gives the connection back when it can carry
    /// another request (`reset`: kept alive; `failAndClose`: closed).
    fn exchange_download(
        mut connection: Connection,
        request: &[u8],
        out: &mut dyn Write,
        offset: i64,
        state: &mut DownloadState,
    ) -> (Option<Connection>, io::Result<()>) {
        let timeout = |state: &DownloadState| -> io::Error {
            DownloadTimeoutException::new(&state.path, state.bytes_received, state.content_length)
                .into()
        };
        let close = |e: io::Error| -> (Option<Connection>, io::Result<()>) { (None, Err(e)) };
        // The request goes behind what the channel still has to write.
        let written = match connection.pending.take() {
            Some(pending) => write_all_flush(connection.get_mut(), &pending.into_bytes()),
            None => Ok(()),
        }
        .and_then(|()| write_all_flush(connection.get_mut(), request));
        if let Err(e) = written {
            return close(if is_timeout(&e) {
                timeout(state)
            } else {
                closed_or(e)
            });
        }
        let head = match read_response_head(&mut connection) {
            Ok(head) => head,
            Err(e) => {
                return close(match head_failure(&e) {
                    HeadFailure::Timeout => timeout(state),
                    HeadFailure::Closed => ClosedChannelException.into(),
                    HeadFailure::Parse => {
                        errors::io_exception("Failed to parse the HTTP response.")
                    }
                    HeadFailure::Other => io_from_repo_fetch(&e),
                });
            }
        };
        let version = head.status_line.split(' ').next().unwrap_or("");
        if version != "HTTP/1.1" {
            return close(
                http_exception(
                    &head,
                    format!("HTTP version 1.1 is required, was: {version}"),
                )
                .into(),
            );
        }
        let content_length_set = head.header("content-length").is_some();
        let chunked = head
            .header("transfer-encoding")
            .is_some_and(|te| te.eq_ignore_ascii_case("chunked"));
        if !content_length_set && !chunked {
            return close(
                http_exception(
                    &head,
                    "Missing 'Content-Length' or 'Transfer-Encoding: chunked' header".to_string(),
                )
                .into(),
            );
        }
        // HttpContentDecompressor: a decoded response has no Content-Length any more.
        let decoder = match content_decoder(&head) {
            Ok(decoder) => decoder,
            Err(e) => return close(e),
        };
        if content_length_set && decoder.is_none() {
            state.content_length = head
                .header("content-length")
                .and_then(|l| l.trim().parse::<i64>().ok())
                .unwrap_or(-1);
        }
        let download_succeeded = head.code == 200;
        let keep_alive = is_keep_alive(&head);

        let framing = body_framing(&head);
        // The body is read through the connection, which is taken back afterwards.
        debug_assert!(connection.pending.is_none());
        let mut body = BodyStream::new(connection.reader, framing);
        let mut raw = RawBody {
            body: &mut body,
            fixed_remaining: match framing {
                BodyFraming::Fixed(n) => Some(n),
                _ => None,
            },
        };
        let mut decoded: Box<dyn Read + '_> = match decoder {
            None => Box::new(&mut raw),
            Some(ContentDecoder::Gzip) => Box::new(flate2::read::MultiGzDecoder::new(&mut raw)),
            Some(ContentDecoder::Deflate) => Box::new(zlib_or_none(&mut raw)),
            Some(ContentDecoder::Snappy) => {
                Box::new(super::snappy::SnappyFrameDecoder::new(&mut raw))
            }
            Some(ContentDecoder::Zstd) => match zstd::stream::read::Decoder::new(&mut raw) {
                Ok(decoder) => Box::new(decoder),
                Err(e) => return close(e),
            },
        };

        let mut skip_bytes = offset.max(0) as u64;
        let mut error_body: Vec<u8> = Vec::new();
        let mut buf = vec![0u8; 64 * 1024];
        let read_result: io::Result<()> = loop {
            let n = match decoded.read(&mut buf) {
                Ok(0) => break Ok(()),
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    // Netty's `DecompressionException` (of the snappy decoder) is a
                    // `RuntimeException`: it fails the download's future unchecked, and Bazel
                    // crashes with it ("FATAL: bazel crashed due to an internal error"; the
                    // oracle on a reserved unskippable snappy chunk, review round 8 S3).
                    if let Some(java) = errors::downcast_ref::<errors::JavaException>(&e)
                        && java.class_name
                            == "io.netty.handler.codec.compression.DecompressionException"
                    {
                        panic!("{}", java.to_java_string());
                    }
                    break Err(e);
                }
            };
            let mut chunk = &buf[..n];
            if skip_bytes > 0 {
                let skip_now = skip_bytes.min(chunk.len() as u64) as usize;
                chunk = &chunk[skip_now..];
                skip_bytes -= skip_now as u64;
            }
            if download_succeeded {
                if let Err(e) = out.write_all(chunk) {
                    break Err(e);
                }
            } else {
                error_body.extend_from_slice(chunk);
            }
            state.bytes_received += chunk.len() as i64;
        };
        drop(decoded);
        if let Err(e) = read_result {
            return close(if is_timeout(&e) { timeout(state) } else { e });
        }
        let Some(connection) = body.into_reader().map(Connection::new) else {
            return close(ClosedChannelException.into());
        };
        // reset(ctx): the connection is closed unless the response keeps it alive; the
        // per-download state is this exchange's own.
        // Java: com/google/devtools/build/lib/remote/http/HttpDownloadHandler.java:229 HttpDownloadHandler.reset
        let kept = keep_alive.then_some(connection);
        if download_succeeded {
            (kept, Ok(()))
        } else {
            // response.status() + "\n" + the body in the response's charset.
            let error_msg = format!(
                "{} {}\n{}",
                head.code,
                head.message,
                decode_charset(&head, &error_body)
            );
            (kept, Err(http_exception(&head, error_msg).into()))
        }
    }

    /// One `UploadCommand` (`uploadAsync` with its refresh of expired credentials). `lease` is
    /// the channel the caller acquired (`acquireUploadChannel()`, on the calling thread).
    // Java: com/google/devtools/build/lib/remote/http/HttpCacheClient.java:634 HttpCacheClient.uploadAsync
    async fn upload_async(
        &self,
        lease: Lease,
        key: &str,
        length: i64,
        blob: &dyn Blob,
        cas_upload: bool,
    ) -> io::Result<()> {
        match self.upload(lease, key, length, blob, cas_upload).await {
            Ok(()) => Ok(()),
            Err(cause) => {
                let Some(http_exception) = errors::downcast_ref::<HttpException>(&cause) else {
                    return Err(cause);
                };
                // If the error is due to an expired auth token and we can reset the input stream,
                // then try again. `reset(in)` succeeds only for a stream with `mark` support (or a
                // `FileInputStream`); the retry then sends the body again from its start (a new
                // stream of the blob).
                if self.auth_token_expired(http_exception) && blob.supports_reset() {
                    // PORT: skipped, Java's catch of a RuntimeException of refreshCredentials (logged as "Unexpected exception"): `refresh_credentials` returns `io::Result`: HttpCacheClient.uploadAsync
                    blocking(|| self.refresh_credentials())?;
                    // uploadAfterCredentialRefresh: its channel is acquired when it runs.
                    // Java: com/google/devtools/build/lib/remote/http/HttpCacheClient.java:696 HttpCacheClient.uploadAfterCredentialRefresh
                    let lease = self.pool.acquire();
                    return self.upload(lease, key, length, blob, cas_upload).await;
                }
                Err(cause)
            }
        }
    }

    /// The acquired channel, `HttpUploadHandler.write` and `channelRead0`,
    /// `releaseUploadChannel`.
    // Java: com/google/devtools/build/lib/remote/http/HttpUploadHandler.java:89 HttpUploadHandler.write
    // Java: com/google/devtools/build/lib/remote/http/HttpUploadHandler.java:54 HttpUploadHandler.channelRead0
    async fn upload(
        &self,
        lease: Lease,
        key: &str,
        length: i64,
        blob: &dyn Blob,
        cas_upload: bool,
    ) -> io::Result<()> {
        let acquired = lease.await?;
        blocking(|| {
            let connection = self.pool.connection(acquired)?;
            let path = construct_path(&self.uri, key, cas_upload);
            let request = match self.request_headers.upload_request(&path, length) {
                Ok(request) => request,
                Err(e) => {
                    // An exception thrown by the handler's `write` fails the promise; the channel
                    // stays open and goes back to the pool.
                    self.pool.release(Some(connection));
                    return Err(e);
                }
            };
            match Self::exchange_upload(
                connection,
                &request,
                blob,
                &path,
                length,
                self.idle_timeout(),
            ) {
                Ok((kept, result)) => {
                    self.pool.release(kept);
                    result
                }
                Err(e) => {
                    self.pool.release(None);
                    Err(e)
                }
            }
        })
    }

    /// Writes the request and its body, reads the response. `Ok((kept, result))` once a
    /// response was read, with the connection when it is kept alive.
    fn exchange_upload(
        mut connection: Connection,
        request: &[u8],
        blob: &dyn Blob,
        path: &str,
        length: i64,
        idle_timeout: Option<Duration>,
    ) -> io::Result<(Option<Connection>, io::Result<()>)> {
        let timeout = || -> io::Error { UploadTimeoutException::new(path, length).into() };
        let write_error = |e: io::Error| {
            if is_timeout(&e) {
                timeout()
            } else {
                closed_or(e)
            }
        };
        // The body: `HttpChunkedInput(new ChunkedStream(data))`, sent as is (the request has a
        // Content-Length, so the encoder adds no chunk framing). The response is read when the
        // event loop hears it (see `write_upload`).
        let mut input: Option<Box<dyn Read + Send + '_>> = None;
        let mut data = |buf: &mut [u8]| -> io::Result<usize> {
            if input.is_none() {
                input = Some(blob.get()?);
            }
            input.as_mut().expect("opened above").read(buf)
        };
        let previous = connection.pending.take();
        let pending = write_upload(
            connection.get_mut(),
            previous,
            request,
            &mut data,
            idle_timeout,
        )
        .map_err(write_error)?;
        let head = match read_response_head(&mut connection) {
            Ok(head) => head,
            Err(e) => {
                return Err(match head_failure(&e) {
                    HeadFailure::Timeout => timeout(),
                    HeadFailure::Closed => ClosedChannelException.into(),
                    HeadFailure::Parse => {
                        errors::io_exception("Failed to parse the HTTP response.")
                    }
                    HeadFailure::Other => io_from_repo_fetch(&e),
                });
            }
        };
        // HttpObjectAggregator: the whole body, at most 10 KiB.
        let framing = body_framing(&head);
        debug_assert!(connection.pending.is_none());
        let mut body = BodyStream::new(connection.reader, framing);
        let mut content: Vec<u8> = Vec::new();
        loop {
            let mut chunk = [0u8; 4096];
            let n = body.read(&mut chunk).map_err(|e| {
                if e.kind == IoExceptionKind::SocketTimeoutException {
                    timeout()
                } else if e.kind == IoExceptionKind::SocketException
                    || e.get_message() == "Premature EOF"
                {
                    ClosedChannelException.into()
                } else {
                    io_from_repo_fetch(&e)
                }
            })?;
            if n == 0 {
                break;
            }
            if content.len() + n > MAX_UPLOAD_RESPONSE_CONTENT {
                // TooLongFrameException, wrapped: `new IOException(t)`.
                // PORT: Netty's message also names the response; only its first part is kept.
                return Err(errors::io_exception(format!(
                    "io.netty.handler.codec.TooLongFrameException: Response entity too large: {}",
                    head.status_line
                )));
            }
            content.extend_from_slice(&chunk[..n]);
        }
        if let BodyFraming::Fixed(_) = framing
            && body.framing() != BodyFraming::Done
        {
            return Err(ClosedChannelException.into());
        }
        let Some(connection) = body.into_reader().map(Connection::new) else {
            return Err(ClosedChannelException.into());
        };
        // `if (!HttpUtil.isKeepAlive(response)) ctx.close()`; otherwise the channel goes back to
        // the pool (`releaseUploadChannel`), also after an answer that came before the whole body
        // was written: the server then reads the channel's next request as the rest of this body.
        // Java: com/google/devtools/build/lib/remote/http/HttpUploadHandler.java:66 HttpUploadHandler.channelRead0
        // Java: com/google/devtools/build/lib/remote/http/HttpCacheClient.java:360 HttpCacheClient.releaseUploadChannel
        let kept = if is_keep_alive(&head) {
            let mut connection = connection;
            let mut pending = pending;
            // The rest of the outbound buffer goes out as the socket takes it: now, and later
            // from the pool (`is_open`) or ahead of the channel's next request.
            match with_upload_channel(connection.reader.get_mut(), |channel| {
                pending.flush(channel)
            }) {
                Ok(_) => {
                    connection.pending = (!pending.is_empty()).then_some(pending);
                    Some(connection)
                }
                // A failed write closes the channel.
                Err(_) => None,
            }
        } else {
            None
        };
        // Supporting more than OK status to be compatible with nginx webdav.
        let result = if !matches!(head.code, 200 | 202 | 201 | 204) {
            let mut error_msg = format!("{} {}", head.code, head.message);
            if !content.is_empty() {
                error_msg.push('\n');
                error_msg.push_str(&decode_charset(&head, &content));
            }
            Err(http_exception(&head, error_msg).into())
        } else {
            Ok(())
        };
        Ok((kept, result))
    }

    /// See <https://tools.ietf.org/html/rfc6750#section-3.1>.
    // Java: com/google/devtools/build/lib/remote/http/HttpCacheClient.java:799 HttpCacheClient.authTokenExpired
    fn auth_token_expired(&self, response: &HttpException) -> bool {
        if self.creds.is_none() {
            return false;
        }
        let value = response.header_values("www-authenticate").join(",");
        if value.starts_with("Bearer") {
            // INVALID_TOKEN_ERROR.matcher(value).find()
            static INVALID_TOKEN_ERROR: std::sync::LazyLock<regex::Regex> =
                std::sync::LazyLock::new(|| {
                    regex::Regex::new(r#"\s*error\s*=\s*"?invalid_token"?"#).unwrap()
                });
            INVALID_TOKEN_ERROR.is_match(&value)
        } else {
            response.status == 401
        }
    }

    // Java: com/google/devtools/build/lib/remote/http/HttpCacheClient.java:814 HttpCacheClient.refreshCredentials
    fn refresh_credentials(&self) -> io::Result<()> {
        let mut last_refresh_time = self.last_refresh_time.lock();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        // Call creds.refresh() at most once per second. The one second was arbitrarily chosen,
        // as a small enough value that we don't expect to interfere with actual token lifetimes,
        // but it should just make sure that potentially hundreds of threads don't call this
        // method at the same time.
        if now - *last_refresh_time > 1000 {
            *last_refresh_time = now;
            if let Some(creds) = &self.creds {
                creds.refresh()?;
            }
        }
        Ok(())
    }
}

/// The download handler's counters for its timeout message.
struct DownloadState {
    path: String,
    bytes_received: i64,
    content_length: i64,
}

/// `get`'s `wrappedOut`: notes that data was written and counts the CAS bytes for resuming.
struct CountingOut<'a> {
    out: &'a mut (dyn Write + Send),
    data_written: &'a AtomicBool,
    cas_bytes_downloaded: Option<&'a AtomicI64>,
}

impl Write for CountingOut<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.data_written.store(true, Ordering::SeqCst);
        let n = self.out.write(buf)?;
        if let Some(count) = self.cas_bytes_downloaded {
            count.fetch_add(n as i64, Ordering::SeqCst);
        }
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

/// The body as `std::io::Read`: the stack's errors as `io::Error`, a connection that ends a
/// fixed-length body early as `ClosedChannelException` (Netty sees the channel go inactive).
struct RawBody<'a> {
    body: &'a mut BodyStream<Stream>,
    fixed_remaining: Option<u64>,
}

impl Read for RawBody<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.body.read(buf).map_err(|e| {
            if e.kind == IoExceptionKind::SocketTimeoutException {
                io::Error::new(io::ErrorKind::TimedOut, "Read timed out")
            } else if e.kind == IoExceptionKind::SocketException
                || e.get_message() == "Premature EOF"
            {
                ClosedChannelException.into()
            } else {
                io_from_repo_fetch(&e)
            }
        })?;
        if let Some(remaining) = &mut self.fixed_remaining {
            if n == 0 && *remaining > 0 {
                return Err(ClosedChannelException.into());
            }
            *remaining -= n as u64;
        }
        Ok(n)
    }
}

/// How `HttpContentDecompressor` decodes a response (`newContentDecoder`).
enum ContentDecoder {
    Gzip,
    Deflate,
    Snappy,
    Zstd,
}

/// The decoder of the response's `Content-Encoding`; `None`: the content is passed on as is.
// Java: io/netty/handler/codec/http/HttpContentDecompressor.java HttpContentDecompressor.newContentDecoder
fn content_decoder(head: &ResponseHead) -> io::Result<Option<ContentDecoder>> {
    let Some(encoding) = head.header("content-encoding") else {
        return Ok(None);
    };
    let encoding = encoding.trim();
    if encoding.eq_ignore_ascii_case("gzip") || encoding.eq_ignore_ascii_case("x-gzip") {
        Ok(Some(ContentDecoder::Gzip))
    } else if encoding.eq_ignore_ascii_case("deflate") || encoding.eq_ignore_ascii_case("x-deflate")
    {
        Ok(Some(ContentDecoder::Deflate))
    } else if encoding.eq_ignore_ascii_case("zstd") {
        Ok(Some(ContentDecoder::Zstd))
    } else if encoding.eq_ignore_ascii_case("snappy") {
        // `new SnappyFrameDecoder()`: checksums are not validated.
        Ok(Some(ContentDecoder::Snappy))
    } else {
        // `br` needs Brotli4j, which the oracle does not bundle; any other coding is left as is.
        Ok(None)
    }
}

/// `ZlibWrapper.ZLIB_OR_NONE`: a zlib stream when the first two bytes are a zlib header, raw
/// deflate otherwise.
fn zlib_or_none<'a>(raw: &'a mut RawBody<'_>) -> Box<dyn Read + 'a> {
    let mut reader = BufReader::new(raw);
    let is_zlib = match reader.fill_buf() {
        Ok([cmf, flg, ..]) => {
            cmf & 0x0f == 8 && (u16::from(*cmf) * 256 + u16::from(*flg)).is_multiple_of(31)
        }
        _ => false,
    };
    if is_zlib {
        Box::new(flate2::bufread::ZlibDecoder::new(reader))
    } else {
        Box::new(flate2::bufread::DeflateDecoder::new(reader))
    }
}

/// `HttpUtil.isKeepAlive(response)`.
fn is_keep_alive(head: &ResponseHead) -> bool {
    let connection = head.header_values("connection").join(",");
    let has_token = |token: &str| {
        connection
            .split(',')
            .any(|t| t.trim().eq_ignore_ascii_case(token))
    };
    if has_token("close") {
        return false;
    }
    if head.status_line.starts_with("HTTP/1.1") {
        true
    } else {
        has_token("keep-alive")
    }
}

/// `new String(bytes, HttpUtil.getCharset(response))`: the `charset` of the Content-Type, else
/// ISO-8859-1.
fn decode_charset(head: &ResponseHead, bytes: &[u8]) -> String {
    let charset = head.header("content-type").and_then(|ct| {
        ct.split(';').skip(1).find_map(|p| {
            let (k, v) = p.split_once('=')?;
            k.trim()
                .eq_ignore_ascii_case("charset")
                .then(|| v.trim().trim_matches('"').to_ascii_lowercase())
        })
    });
    match charset.as_deref() {
        Some("utf-8") | Some("utf8") => String::from_utf8_lossy(bytes).into_owned(),
        // PORT: other charsets than UTF-8 and ISO-8859-1 are read as ISO-8859-1.
        _ => bytes.iter().map(|&b| b as char).collect(),
    }
}

fn http_exception(head: &ResponseHead, message: String) -> HttpException {
    HttpException::new(
        head.code as u16,
        head.message.clone(),
        head.headers.clone(),
        message,
    )
}

/// `cacheMiss(status)`: supporting NO_CONTENT for nginx webdav compatibility.
// Java: com/google/devtools/build/lib/remote/http/HttpCacheClient.java:792 HttpCacheClient.cacheMiss
fn cache_miss(status: u16) -> bool {
    status == 404 || status == 204
}

/// `AbstractHttpHandler.USER_AGENT_VALUE`: `"bazel/" + BlazeVersionInfo.getVersion()`, with
/// `tool_version` the version.
// Java: com/google/devtools/build/lib/remote/http/AbstractHttpHandler.java:41 AbstractHttpHandler.USER_AGENT_VALUE
fn user_agent_value(tool_version: &str) -> String {
    format!("bazel/{tool_version}")
}

/// `constructPath(uri, hash, isCas)`.
// Java: com/google/devtools/build/lib/remote/http/AbstractHttpHandler.java:95 AbstractHttpHandler.constructPath
fn construct_path(uri: &JavaUri, hash: &str, is_cas: bool) -> String {
    let path = uri.get_path().unwrap_or_default();
    let mut builder = String::new();
    builder.push_str(&path);
    if !path.ends_with('/') {
        builder.push('/');
    }
    builder.push_str(if is_cas { CAS_PREFIX } else { AC_PREFIX });
    builder.push_str(hash);
    builder
}

/// `constructHost(uri)`.
// Java: com/google/devtools/build/lib/remote/http/AbstractHttpHandler.java:106 AbstractHttpHandler.constructHost
fn construct_host(uri: &JavaUri) -> String {
    let port = uri.get_port();
    let scheme = uri.get_scheme().unwrap_or("");
    let include_port =
        port > 0 && ((scheme == "http" && port != 80) || (scheme == "https" && port != 443));
    let host = uri.get_host().unwrap_or("");
    if include_port {
        format!("{host}:{port}")
    } else {
        host.to_string()
    }
}

/// `headers.set(name, value)`: replaces every field of that name (case-insensitive), at the end.
fn set_header(headers: &mut Vec<(String, String)>, name: &str, value: &str) {
    headers.retain(|(k, _)| !k.eq_ignore_ascii_case(name));
    headers.push((name.to_string(), value.to_string()));
}

/// `HttpRequestEncoder`: the request line and the header fields (ISO-8859-1).
fn request_head(method: &str, path: &str, headers: &[(String, String)]) -> Vec<u8> {
    let mut head = format!("{method} {path} HTTP/1.1\r\n");
    for (name, value) in headers {
        head.push_str(name);
        head.push_str(": ");
        head.push_str(value);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    blaze_util::string_encoding::latin1_encode_lossy(&head).into_owned()
}

/// `poll(2)` of one descriptor; `Ok(0)` on timeout. `timeout` `None` waits forever.
fn poll_fd(fd: std::os::fd::RawFd, events: i16, timeout: Option<Duration>) -> io::Result<i16> {
    let timeout_ms = match timeout {
        None => -1,
        Some(t) => i32::try_from(t.as_millis()).unwrap_or(i32::MAX),
    };
    let mut pollfd = libc::pollfd {
        fd,
        events,
        revents: 0,
    };
    loop {
        // SAFETY: one valid pollfd for the duration of the call.
        let n = unsafe { libc::poll(&mut pollfd, 1, timeout_ms) };
        if n < 0 {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(e);
        }
        return Ok(if n == 0 { 0 } else { pollfd.revents });
    }
}

/// The time left until `deadline` (`None`: no timeout).
fn remaining(deadline: Option<Instant>) -> Option<Duration> {
    deadline.map(|d| d.saturating_duration_since(Instant::now()))
}

/// `WriteBufferWaterMark.DEFAULT`: a channel turns unwritable when more than the high water
/// mark is pending in its outbound buffer, and writable again below the low one.
const WRITE_BUFFER_LOW_WATER_MARK: usize = 32 * 1024;
const WRITE_BUFFER_HIGH_WATER_MARK: usize = 64 * 1024;
/// `ChannelOutboundBuffer.CHANNEL_OUTBOUND_BUFFER_ENTRY_OVERHEAD` (the default of
/// `io.netty.transport.outboundBufferEntrySizeOverhead`), added to each message's size.
const CHANNEL_OUTBOUND_BUFFER_ENTRY_OVERHEAD: usize = 96;
/// `ChunkedStream.DEFAULT_CHUNK_SIZE`: the pieces `HttpChunkedInput` reads the body in.
const UPLOAD_CHUNK_SIZE: usize = 8192;

/// A channel's `ChannelOutboundBuffer`: the messages written but not yet taken by the socket,
/// with Netty's accounting of their size and the channel's writability.
// Java: io/netty/channel/ChannelOutboundBuffer.java ChannelOutboundBuffer
struct OutboundBuffer {
    entries: VecDeque<Vec<u8>>,
    /// How much of the first entry the socket has taken.
    written: usize,
    pending_size: usize,
    writable: bool,
}

impl OutboundBuffer {
    fn new() -> OutboundBuffer {
        OutboundBuffer {
            entries: VecDeque::new(),
            written: 0,
            pending_size: 0,
            writable: true,
        }
    }

    fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The bytes not yet written, in order.
    fn into_bytes(mut self) -> Vec<u8> {
        let mut bytes = Vec::new();
        if let Some(front) = self.entries.pop_front() {
            bytes.extend_from_slice(&front[self.written..]);
        }
        for entry in self.entries {
            bytes.extend_from_slice(&entry);
        }
        bytes
    }

    // Java: io/netty/channel/ChannelOutboundBuffer.java ChannelOutboundBuffer.addMessage
    fn add(&mut self, message: Vec<u8>) {
        if message.is_empty() {
            return;
        }
        // incrementPendingOutboundBytes
        self.pending_size += message.len() + CHANNEL_OUTBOUND_BUFFER_ENTRY_OVERHEAD;
        if self.pending_size > WRITE_BUFFER_HIGH_WATER_MARK {
            self.writable = false;
        }
        self.entries.push_back(message);
    }

    /// `NioSocketChannel.doWrite`: writes the messages as long as the socket takes them.
    /// Returns whether a message was written completely (the `IdleStateHandler`'s write
    /// listener).
    // Java: io/netty/channel/socket/nio/NioSocketChannel.java NioSocketChannel.doWrite
    // Java: io/netty/channel/ChannelOutboundBuffer.java ChannelOutboundBuffer.removeBytes
    fn flush(&mut self, channel: &mut dyn UploadChannel) -> io::Result<bool> {
        let mut completed = false;
        while let Some(front) = self.entries.front() {
            match channel.write_socket(&front[self.written..]) {
                Ok(n) => {
                    self.written += n;
                    if self.written == front.len() {
                        let size = front.len();
                        self.entries.pop_front();
                        self.written = 0;
                        completed = true;
                        // decrementPendingOutboundBytes
                        self.pending_size -= size + CHANNEL_OUTBOUND_BUFFER_ENTRY_OVERHEAD;
                        if self.pending_size < WRITE_BUFFER_LOW_WATER_MARK {
                            self.writable = true;
                        }
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => return Err(e),
            }
        }
        Ok(completed)
    }
}

/// The socket of an upload's channel, as the event loop drives it.
trait UploadChannel {
    fn fd(&self) -> std::os::fd::RawFd;
    fn set_nonblocking(&self, nonblocking: bool) -> io::Result<()>;
    /// What reaches the outbound buffer for `data`: the data itself, or its TLS records
    /// (`SslHandler.wrap`).
    fn seal(&mut self, data: &[u8]) -> io::Result<Vec<u8>>;
    fn write_socket(&mut self, bytes: &[u8]) -> io::Result<usize>;
    /// After the socket turned readable: whether the server answered (or closed the
    /// connection). For TLS, records that bring no application data (a TLS 1.3 session ticket)
    /// are no answer; plaintext that arrives stays in the connection for the response reader.
    fn answered(&mut self) -> io::Result<bool>;
}

struct PlainChannel<'s, S: Write + std::os::fd::AsRawFd> {
    sock: &'s mut S,
    set_nonblocking: fn(&S, bool) -> io::Result<()>,
}

impl<S: Write + std::os::fd::AsRawFd> UploadChannel for PlainChannel<'_, S> {
    fn fd(&self) -> std::os::fd::RawFd {
        self.sock.as_raw_fd()
    }
    fn set_nonblocking(&self, nonblocking: bool) -> io::Result<()> {
        (self.set_nonblocking)(self.sock, nonblocking)
    }
    fn seal(&mut self, data: &[u8]) -> io::Result<Vec<u8>> {
        Ok(data.to_vec())
    }
    fn write_socket(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.sock.write(bytes)
    }
    fn answered(&mut self) -> io::Result<bool> {
        Ok(true)
    }
}

struct TlsChannel<'s, S: Read + Write + std::os::fd::AsRawFd> {
    tls: &'s mut StreamOwned<ClientConnection, S>,
    set_nonblocking: fn(&S, bool) -> io::Result<()>,
}

impl<S: Read + Write + std::os::fd::AsRawFd> TlsChannel<'_, S> {
    /// `SslHandler` holds application data back (`pendingUnencryptedWrites`) until the
    /// handshake has finished, and fails it after `handshakeTimeoutMillis` (10 s by default):
    /// the handshake is completed here, on the non-blocking socket, before the first write.
    // Java: io/netty/handler/ssl/SslHandler.java SslHandler.handshake
    fn finish_handshake(&mut self) -> io::Result<()> {
        const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
        let deadline = Some(Instant::now() + HANDSHAKE_TIMEOUT);
        while self.tls.conn.is_handshaking() {
            while self.tls.conn.wants_write() {
                match self.tls.conn.write_tls(&mut self.tls.sock) {
                    Ok(_) => {}
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    Err(e) => return Err(e),
                }
            }
            if !self.tls.conn.is_handshaking() {
                break;
            }
            let events = if self.tls.conn.wants_write() {
                libc::POLLIN | libc::POLLOUT
            } else {
                libc::POLLIN
            };
            if poll_fd(self.tls.sock.as_raw_fd(), events, remaining(deadline))? == 0 {
                // SslHandshakeTimeoutException("handshake timed out after 10000ms")
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    errors::JavaException {
                        class_name: "io.netty.handler.ssl.SslHandshakeTimeoutException",
                        message: Some("handshake timed out after 10000ms".to_string()),
                    },
                ));
            }
            match self.tls.conn.read_tls(&mut self.tls.sock) {
                Ok(0) => return Err(io::Error::from(io::ErrorKind::UnexpectedEof)),
                Ok(_) => {
                    self.tls
                        .conn
                        .process_new_packets()
                        .map_err(io::Error::other)?;
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}

impl<S: Read + Write + std::os::fd::AsRawFd> UploadChannel for TlsChannel<'_, S> {
    fn fd(&self) -> std::os::fd::RawFd {
        self.tls.sock.as_raw_fd()
    }
    fn set_nonblocking(&self, nonblocking: bool) -> io::Result<()> {
        (self.set_nonblocking)(&self.tls.sock, nonblocking)
    }
    fn seal(&mut self, data: &[u8]) -> io::Result<Vec<u8>> {
        if self.tls.conn.is_handshaking() {
            self.finish_handshake()?;
        }
        self.tls.conn.writer().write_all(data)?;
        let mut records = Vec::new();
        while self.tls.conn.wants_write() {
            self.tls.conn.write_tls(&mut records)?;
        }
        Ok(records)
    }
    fn write_socket(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.tls.sock.write(bytes)
    }
    fn answered(&mut self) -> io::Result<bool> {
        match self.tls.conn.read_tls(&mut self.tls.sock) {
            Ok(0) => Ok(true),
            Ok(_) => {
                let state = self
                    .tls
                    .conn
                    .process_new_packets()
                    .map_err(io::Error::other)?;
                Ok(state.plaintext_bytes_to_read() > 0 || state.peer_has_closed())
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) =>
            {
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }
}

/// Runs `f` with the upload channel of `stream`, its socket non-blocking.
fn with_upload_channel<T>(
    stream: &mut Stream,
    f: impl FnOnce(&mut dyn UploadChannel) -> io::Result<T>,
) -> io::Result<T> {
    fn run<T>(
        channel: &mut dyn UploadChannel,
        f: impl FnOnce(&mut dyn UploadChannel) -> io::Result<T>,
    ) -> io::Result<T> {
        channel.set_nonblocking(true)?;
        let result = f(channel);
        channel.set_nonblocking(false)?;
        result
    }
    match stream {
        Stream::Tcp(s) => run(
            &mut PlainChannel {
                sock: s,
                set_nonblocking: TcpStream::set_nonblocking,
            },
            f,
        ),
        Stream::Unix(s) => run(
            &mut PlainChannel {
                sock: s,
                set_nonblocking: UnixStream::set_nonblocking,
            },
            f,
        ),
        Stream::TlsTcp(s) => run(
            &mut TlsChannel {
                tls: s,
                set_nonblocking: TcpStream::set_nonblocking,
            },
            f,
        ),
        Stream::TlsUnix(s) => run(
            &mut TlsChannel {
                tls: s,
                set_nonblocking: UnixStream::set_nonblocking,
            },
            f,
        ),
    }
}

/// The upload's writes up to the server's answer, as Netty's event loop makes them:
/// `writeAndFlush(request)`, then `ChunkedWriteHandler` flushes the body chunk by chunk
/// ("Flush each chunk to conserve memory") while the channel is writable; when the socket is
/// full and more than the high water mark is pending, the loop selects. In a select pass the
/// writes come first (`OP_WRITE`: `forceFlush`, and the writability change resumes the
/// chunks), then the reads (`OP_READ`: the response). A server that answers early is thus
/// heard at the first pass in which the channel cannot write on; until then the body goes out
/// as fast as the server takes it.
///
/// Returns the outbound buffer as it is when the answer arrived, or once the whole body is
/// written: what it still holds goes out after the response (see [`flush_rest`]). A timeout is a
/// `TimedOut` error: no read and no completed write within `timeout` (the `IdleTimeoutHandler`'s
/// all-idle timer, which a completed write restarts: `IdleStateHandler`'s write listener).
// Java: io/netty/handler/stream/ChunkedWriteHandler.java ChunkedWriteHandler.doFlush
// Java: io/netty/channel/nio/NioEventLoop.java NioEventLoop.processSelectedKey
// Java: com/google/devtools/build/lib/remote/http/HttpUploadHandler.java:89 HttpUploadHandler.write
fn write_upload(
    stream: &mut Stream,
    pending: Option<OutboundBuffer>,
    request: &[u8],
    data: &mut dyn FnMut(&mut [u8]) -> io::Result<usize>,
    timeout: Option<Duration>,
) -> io::Result<OutboundBuffer> {
    with_upload_channel(stream, |channel| {
        // The request goes behind what the channel still has to write.
        let mut out = pending.unwrap_or_else(OutboundBuffer::new);
        let restart = || timeout.map(|t| Instant::now() + t);
        let mut deadline = restart();
        // writeAndFlush(request)
        let sealed = channel.seal(request)?;
        out.add(sealed);
        if out.flush(channel)? {
            deadline = restart();
        }
        let mut end_of_input = false;
        let mut chunk = vec![0u8; UPLOAD_CHUNK_SIZE];
        loop {
            // ChunkedWriteHandler.doFlush: while the channel is writable, read a chunk and
            // writeAndFlush it.
            while out.writable && !end_of_input {
                let n = loop {
                    match data(&mut chunk) {
                        Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                        other => break other?,
                    }
                };
                if n == 0 {
                    end_of_input = true;
                    break;
                }
                let sealed = channel.seal(&chunk[..n])?;
                out.add(sealed);
                if out.flush(channel)? {
                    deadline = restart();
                }
            }
            if end_of_input && out.is_empty() {
                return Ok(out);
            }
            let events = if out.is_empty() {
                libc::POLLIN
            } else {
                libc::POLLIN | libc::POLLOUT
            };
            let revents = poll_fd(channel.fd(), events, remaining(deadline))?;
            if revents == 0 {
                return Err(io::Error::from(io::ErrorKind::TimedOut));
            }
            if revents & libc::POLLOUT != 0 && out.flush(channel)? {
                deadline = restart();
            }
            if revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0
                && channel.answered()?
            {
                return Ok(out);
            }
        }
    })
}

fn write_all_flush(stream: &mut Stream, bytes: &[u8]) -> io::Result<()> {
    stream.write_all(bytes)?;
    // The socket has a send timeout (the connector's `finish`); this call site retries a flush
    // that fails with an interrupted system call.
    flush_retrying_interrupted_system_calls(stream)
}

fn is_timeout(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
    )
}

/// A write on a connection the peer closed: `ClosedChannelException`.
fn closed_or(e: io::Error) -> io::Error {
    match e.kind() {
        io::ErrorKind::BrokenPipe
        | io::ErrorKind::ConnectionReset
        | io::ErrorKind::ConnectionAborted
        | io::ErrorKind::UnexpectedEof => ClosedChannelException.into(),
        _ => e,
    }
}

enum HeadFailure {
    Timeout,
    Closed,
    Parse,
    Other,
}

/// What a failure to read a response head stands for in Netty.
fn head_failure(e: &IoException) -> HeadFailure {
    if e.kind == IoExceptionKind::SocketTimeoutException {
        HeadFailure::Timeout
    } else if e.kind == IoExceptionKind::SocketException {
        // "Unexpected end of file from server" (the connection closed before a response),
        // "Connection reset".
        HeadFailure::Closed
    } else if e.get_message().starts_with("Invalid Http response")
        || e.get_message().starts_with("HTTP header line is too long")
        || e.get_message().starts_with("Too many HTTP header fields")
    {
        // decoderResult() not successful.
        HeadFailure::Parse
    } else {
        HeadFailure::Other
    }
}

fn io_from_repo_fetch(e: &IoException) -> io::Error {
    errors::io_exception(e.get_message())
}

/// The message the JDK gives a socket error (`strerror` without Rust's " (os error N)").
fn java_io_message(e: &io::Error) -> String {
    blaze_util::io::io_exception_message(e)
}

/// `java.net.UnknownHostException` of a host that does not resolve.
fn unknown_host(host: &str, e: &io::Error) -> io::Error {
    let _ = e;
    io::Error::new(
        io::ErrorKind::NotFound,
        errors::JavaException {
            class_name: "java.net.UnknownHostException",
            message: Some(host.to_string()),
        },
    )
}

/// Netty's `AnnotatedConnectException`: `<reason>: <host>/<address>`.
fn connect_exception(e: &io::Error, host: &str, address: &SocketAddr) -> io::Error {
    let reason = java_io_message(e);
    io::Error::new(
        e.kind(),
        errors::JavaException {
            class_name: "io.netty.channel.AbstractChannel$AnnotatedConnectException",
            message: Some(format!("{reason}: {host}/{address}")),
        },
    )
}

/// Netty epoll's `Errors.newConnectException` for a Unix domain socket:
/// `connect(..) failed: <reason>: <path>`.
fn unix_connect_exception(e: &io::Error, path: &std::path::Path) -> io::Error {
    errors::io_exception(format!(
        "connect(..) failed: {}: {}",
        java_io_message(e),
        path.display()
    ))
}

/// The host the TLS engine is created for (`sslCtx.newEngine(alloc, hostname, port)`).
fn host_for_tls(uri: &JavaUri) -> String {
    uri.get_host().unwrap_or_default().to_string()
}

fn client_connection(tls: &Arc<ClientConfig>, host: &str) -> io::Result<ClientConnection> {
    let server_name =
        ServerName::try_from(host.to_string()).map_err(|e| errors::io_exception(format!("{e}")))?;
    ClientConnection::new(tls.clone(), server_name).map_err(io::Error::other)
}

/// A spawned task that is aborted when its handle is dropped. A task the runtime cancelled (it
/// shut down under the waiter) ends the upload as interrupted, as a Java upload future is
/// cancelled when its event loop group shuts down.
struct AbortOnDrop<T>(tokio::task::JoinHandle<io::Result<T>>);

impl<T> std::future::Future for AbortOnDrop<T> {
    type Output = io::Result<T>;

    fn poll(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<io::Result<T>> {
        std::pin::Pin::new(&mut self.0)
            .poll(cx)
            .map(|result| match result {
                Ok(value) => value,
                Err(e) if e.is_panic() => std::panic::resume_unwind(e.into_panic()),
                Err(_cancelled) => Err(errors::interrupted()),
            })
    }
}

impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Runs blocking network I/O from an async method: on the remote runtime's worker thread
/// (`block_in_place`), or directly on a thread outside a multi-threaded runtime.
fn blocking<T>(f: impl FnOnce() -> T) -> T {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) if handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread => {
            tokio::task::block_in_place(f)
        }
        _ => f(),
    }
}

/// Runs `f` on a thread of the remote runtime's blocking pool; the transfer of one request, as
/// one channel's work on an event loop in Java.
fn on_blocking_thread<T: Send + 'static>(
    f: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> AbortOnDrop<T> {
    AbortOnDrop(crate::runtime::runtime().spawn_blocking(f))
}

/// What a download's thread writes: handed to the task that writes it to the output stream.
struct ChunkSink(tokio::sync::mpsc::Sender<Vec<u8>>);

impl Write for ChunkSink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0
            .blocking_send(buf.to_vec())
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "the download was abandoned"))?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[async_trait]
impl MissingDigestsFinder for HttpCacheClient {
    // Java: com/google/devtools/build/lib/remote/http/HttpCacheClient.java:729 HttpCacheClient.findMissingDigests
    async fn find_missing_digests(
        &self,
        _context: &RemoteActionExecutionContext<'_>,
        digests: &[Digest],
    ) -> io::Result<IndexSet<Digest>> {
        Ok(digests.iter().cloned().collect())
    }
}

#[async_trait]
impl RemoteCacheClient for HttpCacheClient {
    /// Each upload as a task of its own on the remote runtime: its network I/O blocks the task
    /// (`blocking`), and the uploads a caller waits for together (the outputs of an action)
    /// proceed at once, as each upload has its own channel in Java. Dropping the returned future
    /// aborts the task (at its next await; a transfer in progress ends with its socket timeout).
    ///
    /// Java runs `uploadBlobImpl` on the calling thread up to `channelPool.acquire()` (the
    /// retrier's circuit-breaker check, `uploadAsync`, `acquireUploadChannel`), so the uploads
    /// take their channels in call order. The task is therefore polled once here, on the
    /// caller, before it is spawned: that poll runs exactly this part and stops at the
    /// acquisition's [`Lease`], which never completes on the poll that took it.
    // Java: com/google/devtools/build/lib/remote/http/HttpCacheClient.java:720 HttpCacheClient.uploadBlobImpl
    fn upload_blob_owned(
        self: Arc<Self>,
        context: RemoteActionExecutionContext<'static>,
        digest: Digest,
        blob: Arc<dyn Blob>,
    ) -> futures::future::BoxFuture<'static, io::Result<()>> {
        let mut upload: futures::future::BoxFuture<'static, io::Result<()>> =
            Box::pin(async move { self.upload_blob_impl(&context, &digest, &*blob).await });
        let mut cx = std::task::Context::from_waker(futures::task::noop_waker_ref());
        if let std::task::Poll::Ready(result) = upload.as_mut().poll(&mut cx) {
            return Box::pin(std::future::ready(result));
        }
        let task = crate::runtime::runtime().spawn(upload);
        Box::pin(AbortOnDrop(task))
    }

    fn cas_upload_cache(&self) -> &AsyncTaskCacheNoResult<Digest> {
        &self.cas_upload_cache
    }

    // Java: com/google/devtools/build/lib/remote/http/HttpCacheClient.java:605 HttpCacheClient.getServerCapabilities
    fn get_server_capabilities(&self) -> io::Result<ServerCapabilities> {
        let cache_capabilities = CacheCapabilities {
            action_cache_update_capabilities: Some(ActionCacheUpdateCapabilities {
                update_enabled: true,
            }),
            symlink_absolute_path_strategy: symlink_absolute_path_strategy::Value::Allowed as i32,
            ..Default::default()
        };
        Ok(ServerCapabilities {
            cache_capabilities: Some(cache_capabilities),
            ..Default::default()
        })
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    // Java: com/google/devtools/build/lib/remote/http/HttpCacheClient.java:616 HttpCacheClient.getAuthority
    async fn get_authority(&self) -> io::Result<String> {
        Ok(String::new())
    }

    // Java: com/google/devtools/build/lib/remote/http/HttpCacheClient.java:621 HttpCacheClient.downloadActionResult
    async fn download_action_result(
        &self,
        _context: &RemoteActionExecutionContext<'_>,
        action_key: &ActionKey,
        _inline_out_err: bool,
        _inline_output_files: &IndexSet<String>,
    ) -> io::Result<Option<ActionResult>> {
        self.retrier
            .execute_async(|| {
                utils::download_as_action_result(action_key, |digest, data| {
                    // get(...): acquireDownloadChannel() on the calling thread.
                    let lease = self.pool.acquire();
                    async move {
                        let mut data = data;
                        self.get(
                            lease, &digest, &mut data, /* cas_bytes_downloaded= */ None,
                        )
                        .await?;
                        Ok(data)
                    }
                })
            })
            .await
    }

    // Java: com/google/devtools/build/lib/remote/http/HttpCacheClient.java:748 HttpCacheClient.uploadActionResult
    async fn upload_action_result(
        &self,
        _context: &RemoteActionExecutionContext<'_>,
        action_key: &ActionKey,
        action_result: &ActionResult,
    ) -> io::Result<()> {
        let serialized = bytes::Bytes::from(action_result.encode_to_vec());
        let length = serialized.len() as i64;
        let blob = crate::common::remote_cache_client::BytesBlob(serialized);
        // uploadAsync: acquireUploadChannel() on the calling thread.
        let lease = self.pool.acquire();
        self.upload_async(
            lease,
            &action_key.digest().hash,
            length,
            &blob,
            /* cas_upload= */ false,
        )
        .await
    }

    // Java: com/google/devtools/build/lib/remote/http/HttpCacheClient.java:455 HttpCacheClient.downloadBlob
    async fn download_blob(
        &self,
        _context: &RemoteActionExecutionContext<'_>,
        digest: &Digest,
        out: &mut (dyn Write + Send),
    ) -> io::Result<()> {
        let cas_bytes_downloaded = AtomicI64::new(0);
        let cas_bytes_downloaded = &cas_bytes_downloaded;
        // Each attempt's get(...) acquires its channel on the calling thread (the retrier's
        // call), before it waits for anything.
        if self.verify_downloads {
            let digest_out =
                futures::lock::Mutex::new(self.digest_util.new_digest_output_stream(&mut *out));
            let target = &digest_out;
            self.retrier
                .execute_async(|| {
                    let lease = self.pool.acquire();
                    async move {
                        let mut out = target.lock().await;
                        self.get(lease, digest, &mut *out, Some(cas_bytes_downloaded))
                            .await
                    }
                })
                .await?;
            // Utils.verifyBlobContents(digest, digestOut.digest())
            let actual = digest_out.into_inner().digest();
            utils::verify_blob_contents(digest, &actual)?;
        } else {
            let target = futures::lock::Mutex::new(&mut *out);
            let target = &target;
            self.retrier
                .execute_async(|| {
                    let lease = self.pool.acquire();
                    async move {
                        let mut out = target.lock().await;
                        self.get(lease, digest, &mut **out, Some(cas_bytes_downloaded))
                            .await
                    }
                })
                .await?;
        }
        out.flush()
    }

    // Java: com/google/devtools/build/lib/remote/http/HttpCacheClient.java:720 HttpCacheClient.uploadBlobImpl
    async fn upload_blob_impl(
        &self,
        _context: &RemoteActionExecutionContext<'_>,
        digest: &Digest,
        blob: &dyn Blob,
    ) -> io::Result<()> {
        self.retrier
            .execute_async(|| {
                // uploadAsync: acquireUploadChannel() on the calling thread.
                let lease = self.pool.acquire();
                async move {
                    self.upload_async(
                        lease,
                        &digest.hash,
                        digest.size_bytes,
                        blob,
                        /* cas_upload= */ true,
                    )
                    .await
                }
            })
            .await
    }

    // Java: com/google/devtools/build/lib/remote/http/HttpCacheClient.java:764 HttpCacheClient.close
    fn close(&self) {
        if self.is_closed.swap(true, Ordering::SeqCst) {
            return;
        }
        self.pool.close();
    }
}

impl std::fmt::Debug for HttpCacheClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpCacheClient")
            .field("uri", &self.uri.as_str())
            .field("use_tls", &self.use_tls)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod abort_on_drop_tests {
    use super::*;

    /// Review 2026-11-19 round 9, S4: a runtime that shuts down under the waiter cancels the
    /// task; the upload ends as interrupted, not with a panic.
    #[test]
    fn cancelled_task_is_interrupted() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let task = runtime.spawn(async {
            futures::future::pending::<()>().await;
            Ok::<(), io::Error>(())
        });
        runtime.shutdown_background();
        let e = futures::executor::block_on(AbortOnDrop(task)).unwrap_err();
        assert!(errors::is_interrupted(&e), "{e:?}");
    }

    /// Dropping the waiter cancels the transfer: the counterpart of cancelling the consumer of
    /// `RxFutures.toCompletable` / `toListenableFuture`, which cancels the source future
    /// (`RxFuturesTest.toCompletable_disposeCompletable_cancelFuture`,
    /// `toListenableFutureFromCompletable_cancelled`; RxFutures is not applicable, root
    /// 2026-12-13, docs/not-ported.md row RxFutures).
    // PORT: no Java counterpart (the behaviour RxFuturesTest pins, on the port's spawn bridge).
    #[test]
    fn dropping_the_waiter_aborts_the_task() {
        struct SetOnDrop(Arc<AtomicBool>);
        impl Drop for SetOnDrop {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let dropped = Arc::new(AtomicBool::new(false));
        let guard = SetOnDrop(dropped.clone());
        let task = runtime.spawn(async move {
            let _guard = guard;
            futures::future::pending::<()>().await;
            Ok::<(), io::Error>(())
        });
        drop(AbortOnDrop(task));
        let deadline = Instant::now() + Duration::from_secs(10);
        while !dropped.load(Ordering::SeqCst) {
            assert!(Instant::now() < deadline, "the task was not aborted");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

#[cfg(test)]
mod connection_pool_tests {
    //! The order of `FixedChannelPool` / `SimpleChannelPool` acquisitions (review 2026-11-19
    //! round 9, J1: Java acquires each upload's channel on the calling thread, in call order).
    use super::*;
    use std::net::TcpListener;
    use std::task::{Context, Poll};

    fn pool(max: Option<usize>) -> (Arc<ConnectionPool>, TcpListener) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let connector = Connector::new(
            CacheAddress::Inet {
                host: "127.0.0.1".to_string(),
                port,
            },
            None,
            "127.0.0.1".to_string(),
            5,
        );
        (Arc::new(ConnectionPool::new(max, connector)), listener)
    }

    fn local_port(connection: &Connection) -> u16 {
        match connection.get_ref() {
            Stream::Tcp(s) => s.local_addr().unwrap().port(),
            _ => unreachable!(),
        }
    }

    fn poll_once(lease: &mut Lease) -> Poll<io::Result<Acquired>> {
        let mut cx = Context::from_waker(futures::task::noop_waker_ref());
        std::pin::Pin::new(lease).poll(&mut cx)
    }

    fn connection_of(pool: &ConnectionPool, lease: Lease) -> Connection {
        let acquired = futures::executor::block_on(lease).unwrap();
        pool.connection(acquired).unwrap()
    }

    #[test]
    fn lease_never_completes_on_the_poll_that_takes_it() {
        let (pool, _listener) = pool(None);
        let mut lease = pool.acquire();
        assert!(poll_once(&mut lease).is_pending());
        assert!(matches!(
            poll_once(&mut lease),
            Poll::Ready(Ok(Acquired::Connecting(Ok(_))))
        ));
    }

    #[test]
    fn queued_acquisitions_are_served_first_in_first_out() {
        let (pool, _listener) = pool(Some(1));
        let first = pool.acquire();
        let mut second = pool.acquire();
        let mut third = pool.acquire();
        assert!(matches!(second.state, LeaseState::Waiting(_)));
        let connection = connection_of(&pool, first);
        let port = local_port(&connection);
        pool.release(Some(connection));
        // The released connection goes to the oldest queued acquisition.
        assert!(poll_once(&mut third).is_pending());
        match poll_once(&mut second) {
            Poll::Ready(Ok(Acquired::Idle(connection))) => {
                assert_eq!(local_port(&connection), port);
                pool.release(Some(connection));
            }
            _ => panic!("the second acquisition is not served"),
        }
        match poll_once(&mut third) {
            Poll::Ready(Ok(Acquired::Idle(connection))) => {
                assert_eq!(local_port(&connection), port);
                pool.release(Some(connection));
            }
            _ => panic!("the third acquisition is not served"),
        }
    }

    #[test]
    fn idle_connections_are_reused_last_in_first_out() {
        let (pool, _listener) = pool(None);
        let a = pool.acquire();
        let b = pool.acquire();
        let a = connection_of(&pool, a);
        let b = connection_of(&pool, b);
        let b_port = local_port(&b);
        pool.release(Some(a));
        pool.release(Some(b));
        let again = connection_of(&pool, pool.acquire());
        assert_eq!(local_port(&again), b_port);
    }

    /// Not in the Java tests (review round 10, finding 2): an idle connection on which the
    /// server sent unasked bytes is still active (Netty drops the bytes), and is reused; one the
    /// server closed is not.
    #[test]
    fn idle_connection_with_unread_bytes_is_reused() {
        use std::io::Write as _;
        let (pool, listener) = pool(None);
        let a = connection_of(&pool, pool.acquire());
        let a_port = local_port(&a);
        let (mut server_side, _) = listener.accept().unwrap();
        server_side.write_all(b"unasked").unwrap();
        pool.release(Some(a));
        std::thread::sleep(Duration::from_millis(50));
        let again = connection_of(&pool, pool.acquire());
        assert_eq!(local_port(&again), a_port);
        pool.release(Some(again));

        drop(server_side);
        std::thread::sleep(Duration::from_millis(50));
        let fresh = connection_of(&pool, pool.acquire());
        assert_ne!(local_port(&fresh), a_port);
    }

    #[test]
    fn a_dropped_queued_acquisition_passes_its_turn_on() {
        let (pool, _listener) = pool(Some(1));
        let first = pool.acquire();
        let second = pool.acquire();
        let mut third = pool.acquire();
        drop(second);
        let connection = connection_of(&pool, first);
        pool.release(Some(connection));
        assert!(matches!(
            poll_once(&mut third),
            Poll::Ready(Ok(Acquired::Idle(_)))
        ));
    }

    #[test]
    fn an_unused_granted_acquisition_gives_its_slot_back() {
        let (pool, _listener) = pool(Some(1));
        let first = pool.acquire();
        let mut second = pool.acquire();
        drop(first);
        // The dropped acquisition's connect is abandoned; the next one starts its own.
        assert!(matches!(
            poll_once(&mut second),
            Poll::Ready(Ok(Acquired::Connecting(Ok(_))))
        ));
    }

    #[test]
    fn close_fails_queued_acquisitions_with_closed_channel_exception() {
        let (pool, _listener) = pool(Some(1));
        let _first = pool.acquire();
        let second = pool.acquire();
        pool.close();
        let e = futures::executor::block_on(second).err().unwrap();
        assert!(
            errors::downcast_ref::<ClosedChannelException>(&e).is_some(),
            "{e:?}"
        );
        let e = futures::executor::block_on(pool.acquire()).err().unwrap();
        assert_eq!(e.to_string(), "FixedChannelPool was closed");
    }

    /// Not in the Java tests (review round 10, S4): the unlimited pool (`SimpleChannelPool`)
    /// has no closed state, so an acquisition after `close()` connects anew.
    #[test]
    fn unlimited_pool_connects_after_close() {
        let (pool, _listener) = pool(None);
        pool.close();
        let acquired = futures::executor::block_on(pool.acquire()).unwrap();
        let connection = pool.connection(acquired).unwrap();
        pool.release(Some(connection));
        assert_eq!(pool.state.lock().idle.len(), 1);
    }

    /// Not in the Java tests (review round 10, finding 5): a host that resolves is resolved
    /// once, when the client is made; one that does not is left unresolved and resolved at each
    /// connect.
    #[test]
    fn host_is_resolved_once_at_construction() {
        let resolved = Connector::new(
            CacheAddress::Inet {
                host: "localhost".to_string(),
                port: 1,
            },
            None,
            "localhost".to_string(),
            5,
        );
        assert!(resolved.resolved.is_some_and(|a| a.ip().is_loopback()));
        let unresolved = Connector::new(
            CacheAddress::Inet {
                host: "nonexistent.invalid".to_string(),
                port: 1,
            },
            None,
            "nonexistent.invalid".to_string(),
            5,
        );
        assert!(unresolved.resolved.is_none());
        let e = unresolved.start().err().unwrap();
        assert!(
            errors::downcast_ref::<errors::JavaException>(&e)
                .is_some_and(|j| j.class_name == "java.net.UnknownHostException"),
            "{e:?}"
        );
    }

    #[test]
    fn connect_refused_frees_the_slot() {
        let (pool, listener) = pool(Some(1));
        drop(listener);
        let first = pool.acquire();
        let mut second = pool.acquire();
        let acquired = futures::executor::block_on(first).unwrap();
        let e = pool.connection(acquired).err().unwrap();
        assert!(
            e.to_string()
                .starts_with("Connection refused: 127.0.0.1/127.0.0.1:"),
            "{e}"
        );
        assert!(matches!(
            poll_once(&mut second),
            Poll::Ready(Ok(Acquired::Connecting(_)))
        ));
    }
}

#[cfg(test)]
mod tls_read_tests {
    //! Review 2026-11-19 round 9, S3, at the record layer: after an answer that came before the
    //! body was written, the client still holds records it could not send; the response must be
    //! read without writing them first (Netty's `SslHandler` decodes inbound records
    //! independently of its pending writes). `StreamOwned::read` would write them first.
    use super::*;
    use tokio_rustls::rustls::pki_types::pem::PemObject;
    use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer};
    use tokio_rustls::rustls::{ServerConfig, ServerConnection};

    fn mtls_file(name: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/testdata/mtls")
            .join(name)
    }

    /// A socket that delivers the server's records and fails every write, as a write to a
    /// server that reads nothing does once the buffers are full.
    struct NonReadingServer {
        inbound: io::Cursor<Vec<u8>>,
        writes: usize,
    }

    impl Read for NonReadingServer {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.inbound.read(buf)
        }
    }

    impl Write for NonReadingServer {
        fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
            self.writes += 1;
            Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the server reads nothing",
            ))
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// A client connection after the handshake that holds unsent records, and the server's
    /// encrypted answer.
    fn client_with_unsent_records_and_answer(answer: &[u8]) -> (ClientConnection, Vec<u8>) {
        let certs: Vec<CertificateDer<'static>> =
            CertificateDer::pem_file_iter(mtls_file("server.crt"))
                .unwrap()
                .map(|c| c.unwrap())
                .collect();
        let key = PrivateKeyDer::from_pem_file(mtls_file("server.key")).unwrap();
        let server_config = Arc::new(
            ServerConfig::builder()
                .with_no_client_auth()
                .with_single_cert(certs, key)
                .unwrap(),
        );
        let mut options = blaze_optdefs::misc::auth_and_tls_options::AuthAndTLSOptions::default();
        options.tls_certificate = Some(mtls_file("ca.crt").to_str().unwrap().to_string());
        let client_config = Arc::new(
            crate::authandtls::google_auth_utils::http_cache_tls_config("localhost", &options)
                .unwrap(),
        );
        let mut client = client_connection(&client_config, "localhost").unwrap();
        let mut server = ServerConnection::new(server_config).unwrap();
        // The handshake, in memory.
        while client.is_handshaking() || server.is_handshaking() {
            let mut to_server = Vec::new();
            while client.wants_write() {
                client.write_tls(&mut to_server).unwrap();
            }
            if !to_server.is_empty() {
                server.read_tls(&mut &to_server[..]).unwrap();
                server.process_new_packets().unwrap();
            }
            let mut to_client = Vec::new();
            while server.wants_write() {
                server.write_tls(&mut to_client).unwrap();
            }
            if !to_client.is_empty() {
                client.read_tls(&mut &to_client[..]).unwrap();
                client.process_new_packets().unwrap();
            }
        }
        // Body the client could not send.
        client.writer().write_all(&[7u8; 4096]).unwrap();
        assert!(client.wants_write());
        // The server's early answer.
        server.writer().write_all(answer).unwrap();
        let mut records = Vec::new();
        while server.wants_write() {
            server.write_tls(&mut records).unwrap();
        }
        (client, records)
    }

    #[test]
    fn tls_read_reads_the_answer_without_writing_unsent_records() {
        let answer = b"HTTP/1.1 403 Forbidden\r\ncontent-length: 0\r\n\r\n";
        let (client, records) = client_with_unsent_records_and_answer(answer);
        let mut stream = StreamOwned::new(
            client,
            NonReadingServer {
                inbound: io::Cursor::new(records),
                writes: 0,
            },
        );
        let mut buf = [0u8; 256];
        let n = tls_read(&mut stream, &mut buf).unwrap();
        assert_eq!(&buf[..n], &answer[..]);
        assert_eq!(stream.sock.writes, 0);
        assert!(
            stream.conn.wants_write(),
            "the unsent records are still there"
        );
    }

    /// What the fix avoids: `StreamOwned::read` writes the unsent records first, and fails.
    #[test]
    fn stream_owned_read_writes_unsent_records_first() {
        let answer = b"HTTP/1.1 403 Forbidden\r\ncontent-length: 0\r\n\r\n";
        let (client, records) = client_with_unsent_records_and_answer(answer);
        let mut stream = StreamOwned::new(
            client,
            NonReadingServer {
                inbound: io::Cursor::new(records),
                writes: 0,
            },
        );
        let mut buf = [0u8; 256];
        let result = stream.read(&mut buf);
        assert!(stream.sock.writes > 0);
        assert!(result.is_err(), "{result:?}");
    }
}

#[cfg(test)]
mod handler_tests {
    //! Port of `src/test/java/com/google/devtools/build/lib/remote/http/AbstractHttpHandlerTest.java`
    //! (its tests run in `HttpDownloadHandlerTest`, its one subclass at the pin),
    //! `HttpDownloadHandlerTest.java` and `HttpUploadHandlerTest.java`.
    //!
    //! PORT: Java drives each Netty handler alone on an `EmbeddedChannel`. Here the handler's
    //! request is the head its port builds (`RequestHeaders::download_request` /
    //! `upload_request`), and its response side is the exchange (`exchange_download` /
    //! `exchange_upload`) on one end of a Unix socket pair, a thread on the other end playing the
    //! inbound messages as bytes on the wire. `ch.isActive()` / `ch.isOpen()` after the exchange
    //! is whether the exchange gives the connection back; the promise's `isDone()` before the
    //! last inbound message has no counterpart (the blocking exchange returns once, after it).
    //! `verify(out, never()).close()`: the exchange only borrows `out` (`Write` has no close).
    use super::*;
    use crate::common::remote_cache_client::BytesBlob;
    use std::thread::JoinHandle;

    /// `CACHE_URI` of both handler tests.
    const CACHE_URI: &str = "http://storage.googleapis.com:80/cache-bucket";

    /// `DIGEST_UTIL.computeAsUtf8("foo")`.
    fn digest() -> Digest {
        DigestUtil::new(blaze_vfs::DigestHashFunction::Sha256).compute(b"foo")
    }

    /// `new HttpDownloadHandler(credentials, extraHttpHeaders)` with a `DownloadCommand` of
    /// `uri` (the URI a command carries; the port keeps it on the handler state). The version
    /// is `BlazeVersionInfo.getVersion()` of a test, the empty string.
    fn handler(uri: &str, extra_http_headers: &[(&str, &str)]) -> RequestHeaders {
        RequestHeaders {
            uri: JavaUri::create(uri).unwrap(),
            creds: None,
            extra_http_headers: extra_http_headers
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            user_agent: user_agent_value(""),
        }
    }

    /// The `HttpRequest` read from the channel's outbound side.
    struct Request {
        method: String,
        uri: String,
        headers: Vec<(String, String)>,
    }

    impl Request {
        fn parse(bytes: &[u8]) -> Request {
            let text = String::from_utf8(bytes.to_vec()).unwrap();
            let head = text.split("\r\n\r\n").next().unwrap();
            let mut lines = head.split("\r\n");
            let mut request_line = lines.next().unwrap().split(' ');
            let method = request_line.next().unwrap().to_string();
            let uri = request_line.next().unwrap().to_string();
            let headers = lines
                .map(|l| {
                    let (k, v) = l.split_once(": ").unwrap();
                    (k.to_string(), v.to_string())
                })
                .collect();
            Request {
                method,
                uri,
                headers,
            }
        }

        /// `headers().get(name)`: the first value, names case-insensitive.
        fn get(&self, name: &str) -> Option<&str> {
            self.headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v.as_str())
        }

        /// `headers().getAll(name)`.
        fn get_all(&self, name: &str) -> Vec<&str> {
            self.headers
                .iter()
                .filter(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v.as_str())
                .collect()
        }
    }

    /// `ch.writeOneOutbound(cmd, writePromise); ch.readOutbound()` of a download.
    fn download_request(handler: &RequestHeaders, cas_download: bool) -> Request {
        let path = construct_path(&handler.uri, &digest().hash, cas_download);
        Request::parse(&handler.download_request(&path).unwrap())
    }

    /// A channel: the client end as a pool connection, and the peer end.
    fn channel() -> (Connection, UnixStream) {
        let (client, server) = UnixStream::pair().unwrap();
        (
            Connection::new(BufReader::new(Stream::Unix(client))),
            server,
        )
    }

    /// The peer: for each exchange, reads a request head and `body_length` body bytes, then
    /// writes the response. Returns the peer end (kept open) and the bodies it read.
    fn peer(
        mut server: UnixStream,
        exchanges: Vec<(usize, Vec<u8>)>,
    ) -> JoinHandle<(UnixStream, Vec<Vec<u8>>)> {
        std::thread::spawn(move || {
            let mut bodies = Vec::new();
            for (body_length, response) in exchanges {
                let mut head = Vec::new();
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") {
                    server.read_exact(&mut byte).unwrap();
                    head.push(byte[0]);
                }
                let mut body = vec![0u8; body_length];
                server.read_exact(&mut body).unwrap();
                bodies.push(body);
                server.write_all(&response).unwrap();
            }
            (server, bodies)
        })
    }

    /// `exchange_download` of `request` with a fresh download state.
    fn exchange_download(
        connection: Connection,
        request: &[u8],
        out: &mut Vec<u8>,
        offset: i64,
    ) -> (Option<Connection>, io::Result<()>) {
        let mut state = DownloadState {
            path: String::new(),
            bytes_received: 0,
            content_length: -1,
        };
        HttpCacheClient::exchange_download(connection, request, out, offset, &mut state)
    }

    /// `((HttpException) writePromise.cause()).response().status().code()`.
    fn http_status(result: io::Result<()>) -> u16 {
        let e = result.expect_err("expected the promise to fail");
        errors::downcast_ref::<HttpException>(&e)
            .unwrap_or_else(|| panic!("expected an HttpException, was {e:?}"))
            .status
    }

    // ---------------------------------------------------------------------------------------
    // AbstractHttpHandlerTest (run as HttpDownloadHandlerTest).

    // Java: src/test/java/com/google/devtools/build/lib/remote/http/AbstractHttpHandlerTest.java:46 AbstractHttpHandlerTest.basicAuthShouldWork
    #[test]
    fn basic_auth_should_work() {
        let request = download_request(
            &handler("http://user:password@does.not.exist/foo", &[]),
            true,
        );
        assert_eq!(
            request.get("authorization"),
            Some("Basic dXNlcjpwYXNzd29yZA==")
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/remote/http/AbstractHttpHandlerTest.java:59 AbstractHttpHandlerTest.basicAuthShouldNotEnabled
    #[test]
    fn basic_auth_should_not_enabled() {
        let request = download_request(&handler("http://does.not.exist/foo", &[]), true);
        assert!(request.get("authorization").is_none());
    }

    // Java: src/test/java/com/google/devtools/build/lib/remote/http/AbstractHttpHandlerTest.java:71 AbstractHttpHandlerTest.hostDoesntIncludePortHttp
    #[test]
    fn host_doesnt_include_port_http() {
        let request = download_request(&handler("http://does.not.exist/foo", &[]), true);
        assert_eq!(request.get("host"), Some("does.not.exist"));
    }

    // Java: src/test/java/com/google/devtools/build/lib/remote/http/AbstractHttpHandlerTest.java:83 AbstractHttpHandlerTest.hostDoesntIncludePortHttps
    #[test]
    fn host_doesnt_include_port_https() {
        let request = download_request(&handler("https://does.not.exist/foo", &[]), true);
        assert_eq!(request.get("host"), Some("does.not.exist"));
    }

    // Java: src/test/java/com/google/devtools/build/lib/remote/http/AbstractHttpHandlerTest.java:95 AbstractHttpHandlerTest.hostDoesIncludePort
    #[test]
    fn host_does_include_port() {
        let request = download_request(&handler("http://does.not.exist:8080/foo", &[]), true);
        assert_eq!(request.get("host"), Some("does.not.exist:8080"));
    }

    // Java: src/test/java/com/google/devtools/build/lib/remote/http/AbstractHttpHandlerTest.java:107 AbstractHttpHandlerTest.headersDoIncludeUserAgent
    #[test]
    fn headers_do_include_user_agent() {
        let request = download_request(&handler("http://does.not.exist:8080/foo", &[]), true);
        assert_eq!(request.get("user-agent"), Some("bazel/"));
    }

    // Java: src/test/java/com/google/devtools/build/lib/remote/http/AbstractHttpHandlerTest.java:121 AbstractHttpHandlerTest.extraHeadersAreIncluded
    #[test]
    fn extra_headers_are_included() {
        let remote_headers = [("key1", "value1"), ("key2", "value2")];
        let request = download_request(
            &handler("http://does.not.exist:8080/foo", &remote_headers),
            true,
        );
        assert_eq!(request.get("key1"), Some("value1"));
        assert_eq!(request.get("key2"), Some("value2"));
    }

    // Java: src/test/java/com/google/devtools/build/lib/remote/http/AbstractHttpHandlerTest.java:140 AbstractHttpHandlerTest.multipleExtraHeadersAreSupported
    #[test]
    fn multiple_extra_headers_are_supported() {
        let remote_headers = [("key", "value1"), ("key", "value2")];
        let request = download_request(
            &handler("http://does.not.exist:8080/foo", &remote_headers),
            true,
        );
        assert_eq!(request.get_all("key"), vec!["value1", "value2"]);
    }

    // ---------------------------------------------------------------------------------------
    // HttpDownloadHandlerTest.

    /// Test that downloading blobs works from both the Action Cache and the CAS. Also test that
    /// the handler is reusable.
    // Java: src/test/java/com/google/devtools/build/lib/remote/http/HttpDownloadHandlerTest.java:64 HttpDownloadHandlerTest.downloadShouldWork
    #[test]
    fn download_should_work() {
        let handler = handler(CACHE_URI, &[]);
        let (connection, server) = channel();
        let response =
            b"HTTP/1.1 200 OK\r\ncontent-length: 5\r\nconnection: keep-alive\r\n\r\n\x01\x02\x03\x04\x05"
                .to_vec();
        let peer = peer(server, vec![(0, response.clone()), (0, response)]);
        let connection = download_should_work_case(&handler, true, connection);
        download_should_work_case(&handler, false, connection);
        drop(peer.join().unwrap());
    }

    // Java: src/test/java/com/google/devtools/build/lib/remote/http/HttpDownloadHandlerTest.java:70 HttpDownloadHandlerTest.downloadShouldWork
    fn download_should_work_case(
        handler: &RequestHeaders,
        cas_download: bool,
        connection: Connection,
    ) -> Connection {
        let path = construct_path(&handler.uri, &digest().hash, cas_download);
        let bytes = handler.download_request(&path).unwrap();
        let request = Request::parse(&bytes);
        assert_eq!(request.method, "GET");
        assert_eq!(request.get("host"), handler.uri.get_host());
        if cas_download {
            assert_eq!(request.uri, format!("/cache-bucket/cas/{}", digest().hash));
        } else {
            assert_eq!(request.uri, format!("/cache-bucket/ac/{}", digest().hash));
        }

        let mut out = Vec::new();
        let (kept, result) = exchange_download(connection, &bytes, &mut out, 0);
        result.unwrap();
        assert_eq!(out, vec![1, 2, 3, 4, 5]);
        kept.expect("ch.isActive()")
    }

    /// Test that the handler correctly supports http error codes i.e. 404 (NOT FOUND).
    // Java: src/test/java/com/google/devtools/build/lib/remote/http/HttpDownloadHandlerTest.java:103 HttpDownloadHandlerTest.httpErrorsAreSupported
    #[test]
    fn http_errors_are_supported() {
        let handler = handler(CACHE_URI, &[]);
        let (connection, server) = channel();
        let peer = peer(
            server,
            vec![(
                0,
                b"HTTP/1.1 404 Not Found\r\nhost: localhost\r\ncontent-length: 0\r\nconnection: keep-alive\r\n\r\n"
                    .to_vec(),
            )],
        );
        let path = construct_path(&handler.uri, &digest().hash, true);
        let request = handler.download_request(&path).unwrap();
        let mut out = Vec::new();
        let (kept, result) = exchange_download(connection, &request, &mut out, 0);
        assert_eq!(http_status(result), 404);
        // No data should have been written to the OutputStream and it should have been closed.
        assert_eq!(out.len(), 0);
        assert!(kept.is_some(), "ch.isOpen()");
        drop(peer.join().unwrap());
    }

    /// Test that the handler correctly supports http error codes i.e. 404 (NOT FOUND) with a
    /// Content-Length header.
    // Java: src/test/java/com/google/devtools/build/lib/remote/http/HttpDownloadHandlerTest.java:133 HttpDownloadHandlerTest.httpErrorsWithContentAreSupported
    #[test]
    fn http_errors_with_content_are_supported() {
        let handler = handler(CACHE_URI, &[]);
        let (connection, server) = channel();
        let peer = peer(
            server,
            vec![(
                0,
                b"HTTP/1.1 404 Not Found\r\nhost: localhost\r\ncontent-length: 13\r\nconnection: close\r\n\r\nError message"
                    .to_vec(),
            )],
        );
        let path = construct_path(&handler.uri, &digest().hash, true);
        let request = handler.download_request(&path).unwrap();
        let mut out = Vec::new();
        let (kept, result) = exchange_download(connection, &request, &mut out, 0);
        assert_eq!(http_status(result), 404);
        // No data should have been written to the OutputStream and it should have been closed.
        assert_eq!(out.len(), 0);
        assert!(kept.is_none(), "ch.isOpen() is false");
        drop(peer.join().unwrap());
    }

    /// Test that the handler correctly supports downloads at an offset, e.g. on retry.
    // Java: src/test/java/com/google/devtools/build/lib/remote/http/HttpDownloadHandlerTest.java:168 HttpDownloadHandlerTest.downloadAtOffsetShouldWork
    #[test]
    fn download_at_offset_should_work() {
        let handler = handler(CACHE_URI, &[]);
        let (connection, server) = channel();
        let peer = peer(
            server,
            vec![(
                0,
                b"HTTP/1.1 200 OK\r\ncontent-length: 5\r\nconnection: keep-alive\r\n\r\n\x01\x02\x03\x04\x05"
                    .to_vec(),
            )],
        );
        let path = construct_path(&handler.uri, &digest().hash, true);
        let request = handler.download_request(&path).unwrap();
        let mut out = Vec::new();
        let (kept, result) = exchange_download(connection, &request, &mut out, 2);
        result.unwrap();
        assert_eq!(out, vec![3, 4, 5]);
        assert!(kept.is_some(), "ch.isActive()");
        drop(peer.join().unwrap());
    }

    /// Test that the handler correctly supports chunked downloads at an offset, e.g. on retry.
    // Java: src/test/java/com/google/devtools/build/lib/remote/http/HttpDownloadHandlerTest.java:191 HttpDownloadHandlerTest.chunkedDownloadAtOffsetShouldWork
    #[test]
    fn chunked_download_at_offset_should_work() {
        let handler = handler(CACHE_URI, &[]);
        let (connection, server) = channel();
        let peer = peer(
            server,
            vec![(
                0,
                b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\nconnection: keep-alive\r\n\r\n2\r\n\x01\x02\r\n2\r\n\x03\x04\r\n1\r\n\x05\r\n0\r\n\r\n"
                    .to_vec(),
            )],
        );
        let path = construct_path(&handler.uri, &digest().hash, true);
        let request = handler.download_request(&path).unwrap();
        let mut out = Vec::new();
        let (kept, result) = exchange_download(connection, &request, &mut out, 3);
        result.unwrap();
        assert_eq!(out, vec![4, 5]);
        assert!(kept.is_some(), "ch.isActive()");
        drop(peer.join().unwrap());
    }

    // ---------------------------------------------------------------------------------------
    // HttpUploadHandlerTest.
    //
    // PORT: Java's inbound `FullHttpResponse` without content is, on the wire, a response with
    // `content-length: 0` (the aggregated message's length).

    /// `ch.writeOneOutbound(new UploadCommand(CACHE_URI, casUpload, "abcdef", data, 5), ...)`:
    /// the request, then the exchange; the peer reads the 5 body bytes.
    fn upload(
        handler: &RequestHeaders,
        connection: Connection,
        cas_upload: bool,
    ) -> (Request, Option<Connection>, io::Result<()>) {
        let path = construct_path(&handler.uri, "abcdef", cas_upload);
        let bytes = handler.upload_request(&path, 5).unwrap();
        let data = BytesBlob(bytes::Bytes::from_static(&[1, 2, 3, 4, 5]));
        let (kept, result) =
            HttpCacheClient::exchange_upload(connection, &bytes, &data, &path, 5, None)
                .expect("the exchange fails the promise");
        (Request::parse(&bytes), kept, result)
    }

    /// Test that uploading blobs works to both the Action Cache and the CAS. Also test that the
    /// handler is reusable.
    // Java: src/test/java/com/google/devtools/build/lib/remote/http/HttpUploadHandlerTest.java:53 HttpUploadHandlerTest.uploadsShouldWork
    #[test]
    fn uploads_should_work() {
        let handler = handler(CACHE_URI, &[]);
        let (mut connection, server) = channel();
        let statuses = ["200 OK", "201 Created", "202 Accepted", "204 No Content"];
        let mut exchanges = Vec::new();
        for status in statuses {
            let response =
                format!("HTTP/1.1 {status}\r\nconnection: keep-alive\r\ncontent-length: 0\r\n\r\n")
                    .into_bytes();
            exchanges.push((5, response.clone()));
            exchanges.push((5, response));
        }
        let peer = peer(server, exchanges);
        for _status in statuses {
            connection = uploads_should_work_case(&handler, true, connection);
            connection = uploads_should_work_case(&handler, false, connection);
        }
        let (_server, bodies) = peer.join().unwrap();
        // content.readChunk(...).content().readableBytes() == 5, for each upload.
        assert!(bodies.iter().all(|b| b.len() == 5), "{bodies:?}");
    }

    // Java: src/test/java/com/google/devtools/build/lib/remote/http/HttpUploadHandlerTest.java:69 HttpUploadHandlerTest.uploadsShouldWork
    fn uploads_should_work_case(
        handler: &RequestHeaders,
        cas_upload: bool,
        connection: Connection,
    ) -> Connection {
        let (request, kept, result) = upload(handler, connection, cas_upload);
        assert_eq!(request.method, "PUT");
        assert_eq!(request.get("connection"), Some("keep-alive"));
        result.unwrap();
        kept.expect("ch.isOpen()")
    }

    /// Test that the handler correctly supports http error codes i.e. 404 (NOT FOUND).
    // Java: src/test/java/com/google/devtools/build/lib/remote/http/HttpUploadHandlerTest.java:94 HttpUploadHandlerTest.httpErrorsAreSupported
    #[test]
    fn upload_http_errors_are_supported() {
        let handler = handler(CACHE_URI, &[]);
        let (connection, server) = channel();
        let peer = peer(
            server,
            vec![(
                5,
                b"HTTP/1.1 403 Forbidden\r\nconnection: close\r\ncontent-length: 0\r\n\r\n"
                    .to_vec(),
            )],
        );
        let (_request, kept, result) = upload(&handler, connection, true);
        assert_eq!(http_status(result), 403);
        assert!(kept.is_none(), "ch.isOpen() is false");
        let (_server, bodies) = peer.join().unwrap();
        assert_eq!(bodies[0].len(), 5);
    }

    /// Test that the handler correctly supports http error codes i.e. 404 (NOT FOUND) with a
    /// Content-Length header.
    // Java: src/test/java/com/google/devtools/build/lib/remote/http/HttpUploadHandlerTest.java:123 HttpUploadHandlerTest.httpErrorsWithContentAreSupported
    #[test]
    fn upload_http_errors_with_content_are_supported() {
        let handler = handler(CACHE_URI, &[]);
        let (connection, server) = channel();
        let peer = peer(
            server,
            vec![(
                5,
                b"HTTP/1.1 404 Not Found\r\nconnection: keep-alive\r\ncontent-length: 13\r\n\r\nerror message"
                    .to_vec(),
            )],
        );
        let (_request, kept, result) = upload(&handler, connection, true);
        assert_eq!(http_status(result), 404);
        assert!(kept.is_some(), "ch.isOpen()");
        let (_server, bodies) = peer.join().unwrap();
        assert_eq!(bodies[0].len(), 5);
    }
}
