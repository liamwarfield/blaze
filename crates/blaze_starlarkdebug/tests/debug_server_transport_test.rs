//! Port of `DebugServerTransportTest`.
//!
//! Java: src/test/java/com/google/devtools/build/lib/starlarkdebug/server/DebugServerTransportTest.java

use std::io::Write;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};

use blaze_events::StoredEventHandler;
use blaze_protos::starlark_debugging::{
    ContinueExecutionResponse, DebugEvent, DebugRequest, StartDebuggingRequest, debug_event,
    debug_request,
};
use blaze_starlarkdebug::transport::{DebugServerTransport, read_delimited};
use prost::Message;

/// A simple debug client for testing purposes.
// Java: DebugServerTransportTest.java:52 DebugServerTransportTest.MockDebugClient
struct MockDebugClient {
    client_socket: TcpStream,
}

impl MockDebugClient {
    // Java: DebugServerTransportTest.java:55 DebugServerTransportTest.MockDebugClient.connect
    fn connect(timeout: Duration, address: SocketAddr) -> MockDebugClient {
        let start = Instant::now();
        let mut exception = None;
        while start.elapsed() < timeout {
            match TcpStream::connect_timeout(&address, Duration::from_millis(100)) {
                Ok(client_socket) => return MockDebugClient { client_socket },
                Err(e) => exception = Some(e),
            }
        }
        panic!("Couldn't connect to the debug server: {exception:?}");
    }

    /// The events available on the socket now.
    // Java: DebugServerTransportTest.java:73 DebugServerTransportTest.MockDebugClient.readEvents
    fn read_events(&mut self) -> Vec<DebugEvent> {
        let mut events = Vec::new();
        self.client_socket.set_nonblocking(true).unwrap();
        let mut probe = [0u8; 1];
        // InputStream.available() != 0
        while self.client_socket.peek(&mut probe).is_ok_and(|n| n > 0) {
            self.client_socket.set_nonblocking(false).unwrap();
            events.push(
                read_delimited::<DebugEvent>(&mut self.client_socket)
                    .unwrap()
                    .unwrap(),
            );
            self.client_socket.set_nonblocking(true).unwrap();
        }
        self.client_socket.set_nonblocking(false).unwrap();
        events
    }

    // Java: DebugServerTransportTest.java:81 DebugServerTransportTest.MockDebugClient.sendRequest
    fn send_request(&mut self, request: &DebugRequest) {
        self.client_socket
            .write_all(&request.encode_length_delimited_to_vec())
            .unwrap();
    }
}

/// IPv6 localhost if it can be bound, else IPv4 localhost.
// Java: DebugServerTransportTest.java:86 DebugServerTransportTest.getServerSocket
fn get_server_socket() -> TcpListener {
    TcpListener::bind("[::1]:0")
        .or_else(|_| TcpListener::bind("127.0.0.1:0"))
        .unwrap()
}

#[test]
fn test_connect_and_receive_request() {
    let server_socket = get_server_socket();
    let address = server_socket.local_addr().unwrap();
    let events = Arc::new(StoredEventHandler::new());
    let future = std::thread::spawn(move || {
        DebugServerTransport::create_and_wait_for_client(events, server_socket, false)
    });
    let mut client = MockDebugClient::connect(Duration::from_secs(10), address);
    let server_transport = future.join().unwrap().expect("transport");

    let request = DebugRequest {
        sequence_number: 10,
        payload: Some(debug_request::Payload::StartDebugging(
            StartDebuggingRequest::default(),
        )),
    };
    client.send_request(&request);
    assert_eq!(server_transport.read_client_request(), Some(request));
    server_transport.close().unwrap();
}

#[test]
fn test_connect_and_post_event() {
    let server_socket = get_server_socket();
    let address = server_socket.local_addr().unwrap();
    let events = Arc::new(StoredEventHandler::new());
    let future = std::thread::spawn(move || {
        DebugServerTransport::create_and_wait_for_client(events, server_socket, false)
    });
    let mut client = MockDebugClient::connect(Duration::from_secs(10), address);
    let server_transport = future.join().unwrap().expect("transport");

    let event = DebugEvent {
        sequence_number: 10,
        payload: Some(debug_event::Payload::ContinueExecution(
            ContinueExecutionResponse::default(),
        )),
    };
    server_transport.post_event(&event);
    assert_eq!(client.read_events(), [event]);
    server_transport.close().unwrap();
}
