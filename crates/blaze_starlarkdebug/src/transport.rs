//! Port of `DebugServerTransport`: the socket between the debug server and its one client,
//! carrying length-delimited `DebugRequest` / `DebugEvent` protos.

use std::io::{self, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use blaze_events::{Event, EventHandler};
use blaze_protos::starlark_debugging::{DebugEvent, DebugRequest};
use parking_lot::Mutex;
use prost::Message;

use crate::event_helper;

/// Called with the listening port before the server waits for its client (tests).
pub type ListenPortCallback = Box<dyn Fn(u16) + Send + Sync>;

// Java: com/google/devtools/build/lib/starlarkdebug/server/DebugServerTransport.java:38 DebugServerTransport.onListenPortCallbackForTests
static ON_LISTEN_PORT_CALLBACK_FOR_TESTS: parking_lot::RwLock<Option<ListenPortCallback>> =
    parking_lot::RwLock::new(None);

/// Sets `DebugServerTransport.onListenPortCallbackForTests` (`None`: Java's no-op default).
pub fn set_on_listen_port_callback_for_tests(callback: Option<ListenPortCallback>) {
    *ON_LISTEN_PORT_CALLBACK_FOR_TESTS.write() = callback;
}

/// Manages the connection to and communication with the remote debug client.
// Java: com/google/devtools/build/lib/starlarkdebug/server/DebugServerTransport.java:34 DebugServerTransport
pub struct DebugServerTransport {
    event_handler: Arc<dyn EventHandler>,
    client_socket: TcpStream,
    request_stream: Mutex<BufReader<TcpStream>>,
    event_stream: Mutex<TcpStream>,
    verbose_logging: bool,
    closed: AtomicBool,
}

impl DebugServerTransport {
    /// Sets up the server transport and blocks while waiting for an incoming connection.
    // Java: com/google/devtools/build/lib/starlarkdebug/server/DebugServerTransport.java:41 DebugServerTransport.createAndWaitForClient
    pub fn create_and_wait_for_client(
        event_handler: Arc<dyn EventHandler>,
        server_socket: TcpListener,
        verbose_logging: bool,
    ) -> io::Result<DebugServerTransport> {
        // TODO(bazel-team): reject remote connections when running in a remote environment?
        event_handler.handle(&Event::progress("Waiting for debugger..."));
        if let Some(callback) = &*ON_LISTEN_PORT_CALLBACK_FOR_TESTS.read() {
            callback(server_socket.local_addr()?.port());
        }
        let (client_socket, _) = server_socket.accept()?;
        // ServerSocket.close() after the one connection: nothing else is accepted.
        drop(server_socket);
        event_handler.handle(&Event::info(
            "Debugger connection successfully established.",
        ));
        Ok(DebugServerTransport {
            event_handler,
            request_stream: Mutex::new(BufReader::new(client_socket.try_clone()?)),
            event_stream: Mutex::new(client_socket.try_clone()?),
            client_socket,
            verbose_logging,
            closed: AtomicBool::new(false),
        })
    }

    /// Blocks waiting for a properly-formed client request. Returns `None` if the client
    /// connection is closed.
    // Java: com/google/devtools/build/lib/starlarkdebug/server/DebugServerTransport.java:87 DebugServerTransport.readClientRequest
    pub fn read_client_request(&self) -> Option<DebugRequest> {
        let mut stream = self.request_stream.lock();
        match read_delimited(&mut *stream) {
            Ok(Some(request)) => {
                if self.verbose_logging {
                    self.event_handler.handle(&Event::debug(format!(
                        "Received debug client request:\n{}",
                        crate::text_format(&request)
                    )));
                }
                Some(request)
            }
            // parseDelimitedFrom returns null at the end of the stream.
            Ok(None) => {
                if self.verbose_logging {
                    self.event_handler
                        .handle(&Event::debug("Received debug client request:\nnull"));
                }
                None
            }
            Err(e) => {
                self.handle_parsing_error(&e);
                None
            }
        }
    }

    // Java: com/google/devtools/build/lib/starlarkdebug/server/DebugServerTransport.java:96 DebugServerTransport.handleParsingError
    fn handle_parsing_error(&self, e: &io::Error) {
        if self.is_closed() {
            // an IOException is expected when the client disconnects -- no need to log an error
            return;
        }
        let message = parsing_error_message(e);
        self.post_event(&event_helper::error(&message));
        self.event_handler.handle(&Event::error(message));
    }

    /// Posts a debug event.
    // Java: com/google/devtools/build/lib/starlarkdebug/server/DebugServerTransport.java:108 DebugServerTransport.postEvent
    pub fn post_event(&self, event: &DebugEvent) {
        if self.verbose_logging {
            self.event_handler.handle(&Event::debug(format!(
                "Sending debug event:\n{}",
                crate::text_format(event)
            )));
        }
        let mut stream = self.event_stream.lock();
        let bytes = event.encode_length_delimited_to_vec();
        if let Err(e) = stream.write_all(&bytes).and_then(|()| stream.flush()) {
            self.event_handler
                .handle(&Event::error(send_failure_message(&e)));
        }
    }

    // Java: com/google/devtools/build/lib/starlarkdebug/server/DebugServerTransport.java:126 DebugServerTransport.close
    pub fn close(&self) -> io::Result<()> {
        self.closed.store(true, Ordering::SeqCst);
        // `Socket.close()`: the socket is closed also when the peer has gone (shutting down a
        // socket that is no longer connected is no failure of the close).
        match self.client_socket.shutdown(std::net::Shutdown::Both) {
            Err(e) if e.kind() == io::ErrorKind::NotConnected => Ok(()),
            r => r,
        }
    }

    // Java: com/google/devtools/build/lib/starlarkdebug/server/DebugServerTransport.java:131 DebugServerTransport.isClosed
    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }
}

/// `InvalidProtocolBufferException.truncatedMessage()`'s message.
// Java (protobuf-java 33.4): java/core/src/main/java/com/google/protobuf/InvalidProtocolBufferException.java:91 InvalidProtocolBufferException.truncatedMessage
const TRUNCATED_MESSAGE: &str = "While parsing a protocol message, the input ended unexpectedly \
     in the middle of a field.  This could mean either that the input has been truncated or that \
     an embedded message misreported its own length.";

/// `InvalidProtocolBufferException.malformedVarint()`'s message.
// Java (protobuf-java 33.4): java/core/src/main/java/com/google/protobuf/InvalidProtocolBufferException.java:105 InvalidProtocolBufferException.malformedVarint
const MALFORMED_VARINT: &str = "CodedInputStream encountered a malformed varint.";

/// `Message.parseDelimitedFrom`: a varint length and that many bytes; `None` at the end of the
/// stream.
// Java (protobuf-java 33.4): java/core/src/main/java/com/google/protobuf/AbstractParser.java:218 AbstractParser.parsePartialDelimitedFrom
pub fn read_delimited<M: Message + Default>(stream: &mut impl Read) -> io::Result<Option<M>> {
    let Some(first_byte) = read_byte(stream)? else {
        return Ok(None);
    };
    let size = read_raw_varint32(first_byte, stream)?;
    // `new LimitedInputStream(input, size)`: a limit of zero or less reads nothing.
    let limit = u64::try_from(size).unwrap_or(0);
    let mut buffer = Vec::new();
    Read::by_ref(stream).take(limit).read_to_end(&mut buffer)?;
    // Java parses the limited stream as it reads it (AbstractParser.java:189-198): a stream that
    // ends inside a field throws truncatedMessage(); one that ends between two fields is the end
    // of the message (CodedInputStream.isAtEnd), and the fields read are the result.
    if (buffer.len() as u64) < limit && ends_inside_a_field(&buffer) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            TRUNCATED_MESSAGE,
        ));
    }
    M::decode(buffer.as_slice())
        .map(Some)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))
}

/// `InputStream.read()`: the next byte, `None` at the end of the stream.
fn read_byte(stream: &mut impl Read) -> io::Result<Option<u8>> {
    let mut byte = [0u8; 1];
    loop {
        match stream.read(&mut byte) {
            Ok(0) => return Ok(None),
            Ok(_) => return Ok(Some(byte[0])),
            // The JDK's socket read retries a call the signal interrupted.
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

/// `CodedInputStream.readRawVarint32(firstByte, input)`: a varint of up to ten bytes, of which
/// the low 32 bits are the result.
// Java (protobuf-java 33.4): java/core/src/main/java/com/google/protobuf/CodedInputStream.java:638 CodedInputStream.readRawVarint32
fn read_raw_varint32(first_byte: u8, input: &mut impl Read) -> io::Result<i32> {
    if first_byte & 0x80 == 0 {
        return Ok(i32::from(first_byte));
    }
    let truncated = || io::Error::new(io::ErrorKind::InvalidData, TRUNCATED_MESSAGE);
    let mut result = i32::from(first_byte & 0x7f);
    let mut offset = 7;
    while offset < 32 {
        let b = read_byte(input)?.ok_or_else(truncated)?;
        result |= i32::from(b & 0x7f) << offset;
        if b & 0x80 == 0 {
            return Ok(result);
        }
        offset += 7;
    }
    // Keep reading up to 64 bits.
    while offset < 64 {
        let b = read_byte(input)?.ok_or_else(truncated)?;
        if b & 0x80 == 0 {
            return Ok(result);
        }
        offset += 7;
    }
    Err(io::Error::new(io::ErrorKind::InvalidData, MALFORMED_VARINT))
}

/// Why a walk over a message's wire format stopped before the end of its bytes.
#[derive(Debug, PartialEq)]
enum WireStop {
    /// The bytes end inside a field (Java: `truncatedMessage()`).
    Truncated,
    /// Something else Java's parse rejects first (left to the decoder).
    Other,
}

/// Whether a message's bytes end inside one of its fields, where Java's streaming parse of a
/// stream that ended early throws `truncatedMessage()`: inside a tag, a varint, a fixed-width
/// value, or a length-delimited value (a string, bytes, or an embedded message, whose
/// `readMessage` checks `getBytesUntilLimit() != 0`, CodedInputStream.java:938). A stream that
/// ends between two fields is the message's end.
// PORT: Java parses while it reads; here the bytes are read first, and this finds whether Java's
// parse would have met the end of the stream inside a field. A stop for any other reason (a
// zero tag, a bad wire type, an unclosed group) goes to the decoder, as before.
fn ends_inside_a_field(bytes: &[u8]) -> bool {
    let mut pos = 0;
    walk_fields(bytes, &mut pos, None, 0) == Err(WireStop::Truncated)
}

/// Walks the fields from `pos` to the end of `bytes`, or to the end tag of `group`.
fn walk_fields(
    bytes: &[u8],
    pos: &mut usize,
    group: Option<u64>,
    depth: u32,
) -> Result<(), WireStop> {
    // CodedInputStream's default recursion limit (CodedInputStream.java:43).
    if depth > 100 {
        return Err(WireStop::Other);
    }
    while *pos < bytes.len() {
        let tag = wire_varint(bytes, pos)?;
        let field = tag >> 3;
        if field == 0 {
            return Err(WireStop::Other);
        }
        match tag & 7 {
            0 => {
                wire_varint(bytes, pos)?;
            }
            1 => wire_skip(bytes, pos, 8)?,
            2 => {
                // readRawVarint32: a negative size is not a truncation.
                let size = wire_varint(bytes, pos)? as u32 as i32;
                let size = u64::try_from(size).map_err(|_| WireStop::Other)?;
                wire_skip(bytes, pos, size)?;
            }
            3 => walk_fields(bytes, pos, Some(field), depth + 1)?,
            4 => {
                return if group == Some(field) {
                    Ok(())
                } else {
                    Err(WireStop::Other)
                };
            }
            5 => wire_skip(bytes, pos, 4)?,
            _ => return Err(WireStop::Other),
        }
    }
    match group {
        // A group the bytes end in fails on its end tag (invalidEndTag), not as a truncation.
        Some(_) => Err(WireStop::Other),
        None => Ok(()),
    }
}

/// A varint of up to ten bytes at `pos`.
fn wire_varint(bytes: &[u8], pos: &mut usize) -> Result<u64, WireStop> {
    let mut result = 0u64;
    for i in 0..10 {
        let b = *bytes.get(*pos).ok_or(WireStop::Truncated)?;
        *pos += 1;
        result |= u64::from(b & 0x7f) << (7 * i);
        if b & 0x80 == 0 {
            return Ok(result);
        }
    }
    Err(WireStop::Other)
}

/// Skips `n` bytes at `pos`.
fn wire_skip(bytes: &[u8], pos: &mut usize, n: u64) -> Result<(), WireStop> {
    let left = (bytes.len() - *pos) as u64;
    if n > left {
        return Err(WireStop::Truncated);
    }
    *pos += n as usize;
    Ok(())
}

/// The error text of [`DebugServerTransport::handle_parsing_error`]: `e.getMessage()` of the
/// `IOException` of the request's read. The JDK's socket read gives "Connection reset" for a
/// reset connection (NioSocketImpl.implRead turns the ConnectionResetException of the native
/// read into `new SocketException("Connection reset")`; shown on the oracle's JDK 25.0.2,
/// debugger-fix/ioerr/probe/oracle-jdk.txt); any other operating-system error gives the
/// strerror text.
// Java: com/google/devtools/build/lib/starlarkdebug/server/DebugServerTransport.java:107 DebugServerTransport.handleParsingError
fn parsing_error_message(e: &io::Error) -> String {
    let text = if e.kind() == io::ErrorKind::ConnectionReset && e.raw_os_error().is_some() {
        // Java (JDK): java.base/share/classes/sun/nio/ch/NioSocketImpl.java NioSocketImpl.implRead
        "Connection reset".to_owned()
    } else {
        blaze_util::io::io_exception_message(e)
    };
    format!("Error parsing debug request: {text}")
}

/// The error text of [`DebugServerTransport::post_event`]: `e.getMessage()` of the socket's
/// `IOException`: the JDK's socket write gives the strerror text ("Broken pipe", "Connection
/// reset by peer"; shown on the oracle's JDK 25.0.2, debugger-fix/ioerr/probe/oracle-jdk.txt).
// Java: com/google/devtools/build/lib/starlarkdebug/server/DebugServerTransport.java:121 DebugServerTransport.postEvent
fn send_failure_message(e: &io::Error) -> String {
    format!(
        "Failed to send debug event to client: {}",
        blaze_util::io::io_exception_message(e)
    )
}

#[cfg(test)]
mod truncated_request_tests {
    use super::{TRUNCATED_MESSAGE, parsing_error_message, read_delimited};
    use blaze_protos::starlark_debugging::{DebugRequest, EvaluateRequest, debug_request};
    use prost::Message;

    fn request() -> DebugRequest {
        DebugRequest {
            sequence_number: 7,
            payload: Some(debug_request::Payload::Evaluate(EvaluateRequest {
                thread_id: 1,
                statement: "x + 1".to_owned(),
            })),
        }
    }

    #[test]
    fn a_stream_that_ends_inside_the_length_gives_truncated_message() {
        let e = read_delimited::<DebugRequest>(&mut &[0x80u8][..]).unwrap_err();
        assert_eq!(e.to_string(), TRUNCATED_MESSAGE);
        // What DebugServerTransport.handleParsingError prints (DebugServerTransport.java:107).
        assert_eq!(
            parsing_error_message(&e),
            "Error parsing debug request: While parsing a protocol message, the input ended \
             unexpectedly in the middle of a field.  This could mean either that the input has \
             been truncated or that an embedded message misreported its own length."
        );
    }

    #[test]
    fn a_stream_that_ends_inside_a_field_gives_truncated_message() {
        let body = request().encode_to_vec();
        let mut bytes = vec![body.len() as u8];
        // Cut inside the embedded EvaluateRequest's statement.
        bytes.extend_from_slice(&body[..body.len() - 2]);
        let e = read_delimited::<DebugRequest>(&mut bytes.as_slice()).unwrap_err();
        assert_eq!(e.to_string(), TRUNCATED_MESSAGE);
    }

    #[test]
    fn a_stream_that_ends_between_fields_gives_the_fields_read() {
        // Java's streaming parse stops at the end of the stream between two fields
        // (CodedInputStream.isAtEnd) and returns what it read.
        let body = DebugRequest {
            sequence_number: 7,
            payload: None,
        }
        .encode_to_vec();
        let mut bytes = vec![(body.len() + 5) as u8];
        bytes.extend_from_slice(&body);
        let read = read_delimited::<DebugRequest>(&mut bytes.as_slice()).unwrap();
        assert_eq!(read.map(|r| r.sequence_number), Some(7));
    }

    #[test]
    fn a_negative_length_reads_an_empty_message() {
        // readRawVarint32 gives -1; LimitedInputStream with a limit of -1 reads nothing.
        let bytes = [0xffu8, 0xff, 0xff, 0xff, 0x0f, 0x08, 0x07];
        let read = read_delimited::<DebugRequest>(&mut &bytes[..]).unwrap();
        assert_eq!(read, Some(DebugRequest::default()));
    }

    #[test]
    fn a_complete_request_reads_as_before() {
        let body = request().encode_to_vec();
        let mut bytes = vec![body.len() as u8];
        bytes.extend_from_slice(&body);
        assert_eq!(
            read_delimited::<DebugRequest>(&mut bytes.as_slice()).unwrap(),
            Some(request())
        );
    }
}

#[cfg(test)]
mod io_message_tests {
    use super::{parsing_error_message, send_failure_message};
    use std::io;

    #[test]
    fn send_failure_prints_the_os_message_without_the_error_number() {
        // EPIPE: the peer has gone (the JVM, like Blaze, ignores SIGPIPE).
        assert_eq!(
            send_failure_message(&io::Error::from_raw_os_error(32)),
            "Failed to send debug event to client: Broken pipe"
        );
        // ECONNRESET on the write: strerror's text.
        assert_eq!(
            send_failure_message(&io::Error::from_raw_os_error(104)),
            "Failed to send debug event to client: Connection reset by peer"
        );
    }

    #[test]
    fn parsing_error_prints_the_os_message_without_the_error_number() {
        // ECONNRESET on the read: the JDK's own text, not strerror's "Connection reset by peer".
        assert_eq!(
            parsing_error_message(&io::Error::from_raw_os_error(104)),
            "Error parsing debug request: Connection reset"
        );
        // A message that is not an operating-system error stays as it is.
        assert_eq!(
            parsing_error_message(&io::Error::new(
                io::ErrorKind::InvalidData,
                "CodedInputStream encountered a malformed varint."
            )),
            "Error parsing debug request: CodedInputStream encountered a malformed varint."
        );
    }
}
