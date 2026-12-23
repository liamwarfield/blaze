//! Port of src/test/java/com/google/devtools/build/lib/buildeventservice/DelayingPublishBuildEventService.java:
//! a `PublishBuildEvent` service for the module tests that can sleep at set points or fail the
//! stream.
//!
//! PORT: Java serves it in process (`InProcessServerBuilder`, the backend `inprocess`); here it
//! listens on `127.0.0.1:0` and the tests pass `--bes_backend=grpc://127.0.0.1:<port>`, as the
//! other tests of this crate do. Java's assertions inside the handlers fail the call; here a
//! failed check ends the call with `UNKNOWN` and the check's text, so the test sees it in the
//! upload's error.
// Java: src/test/java/com/google/devtools/build/lib/buildeventservice/DelayingPublishBuildEventService.java:49 DelayingPublishBuildEventService

use std::collections::BTreeSet;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use blaze_bes::stubs::publish_build_event_server::{PublishBuildEvent, PublishBuildEventServer};
use blaze_protos::google::devtools::build::v1::build_event::Event;
use blaze_protos::google::devtools::build::v1::build_event::build_component_stream_finished::FinishType;
use blaze_protos::google::devtools::build::v1::{
    PublishBuildToolEventStreamRequest, PublishBuildToolEventStreamResponse,
    PublishLifecycleEventRequest,
};
use blaze_protos::google::protobuf::Empty;
use blaze_remote::reapi::RequestMetadata;
use blaze_remote::util::tracing_metadata_utils::METADATA_KEY;
use parking_lot::Mutex;
use prost::Message as _;
use tokio_stream::Stream;
use tokio_stream::wrappers::ReceiverStream;
use tonic::{Code, Request, Response, Status, Streaming};

/// The service's settings (Java: its `@GuardedBy("this")` fields).
#[derive(Clone)]
struct Settings {
    delay_before_closing_stream: Duration,
    delay_before_half_closing_stream: Duration,
    error_message: Option<String>,
    error_code: Code,
    error_early_in_stream: bool,
}

/// The service; clones share the settings and the request count.
#[derive(Clone)]
pub struct DelayingPublishBuildEventService {
    settings: Arc<Mutex<Settings>>,
    requests_received: Arc<AtomicUsize>,
}

impl Default for DelayingPublishBuildEventService {
    fn default() -> Self {
        DelayingPublishBuildEventService {
            settings: Arc::new(Mutex::new(Settings {
                delay_before_closing_stream: Duration::ZERO,
                delay_before_half_closing_stream: Duration::ZERO,
                error_message: None,
                error_code: Code::DataLoss,
                error_early_in_stream: false,
            })),
            requests_received: Arc::new(AtomicUsize::new(0)),
        }
    }
}

#[allow(dead_code)]
impl DelayingPublishBuildEventService {
    // Java: src/test/java/com/google/devtools/build/lib/buildeventservice/DelayingPublishBuildEventService.java:106 DelayingPublishBuildEventService.setErrorMessage
    pub fn set_error_message(&self, error_message: &str) {
        self.set_error_message_and_code(error_message, Code::DataLoss);
    }

    // Java: src/test/java/com/google/devtools/build/lib/buildeventservice/DelayingPublishBuildEventService.java:110 DelayingPublishBuildEventService.setErrorMessageAndCode
    pub fn set_error_message_and_code(&self, error_message: &str, code: Code) {
        let mut settings = self.settings.lock();
        settings.error_message = Some(error_message.to_owned());
        settings.error_code = code;
    }

    // Java: src/test/java/com/google/devtools/build/lib/buildeventservice/DelayingPublishBuildEventService.java:115 DelayingPublishBuildEventService.setErrorEarlyInStream
    pub fn set_error_early_in_stream(&self, error_early_in_stream: bool) {
        self.settings.lock().error_early_in_stream = error_early_in_stream;
    }

    // Java: src/test/java/com/google/devtools/build/lib/buildeventservice/DelayingPublishBuildEventService.java:119 DelayingPublishBuildEventService.setDelayBeforeClosingStream
    pub fn set_delay_before_closing_stream(&self, delay: Duration) {
        self.settings.lock().delay_before_closing_stream = delay;
    }

    // Java: src/test/java/com/google/devtools/build/lib/buildeventservice/DelayingPublishBuildEventService.java:123 DelayingPublishBuildEventService.setDelayBeforeHalfClosingStream
    pub fn set_delay_before_half_closing_stream(&self, delay: Duration) {
        self.settings.lock().delay_before_half_closing_stream = delay;
    }

    // Java: src/test/java/com/google/devtools/build/lib/buildeventservice/DelayingPublishBuildEventService.java:127 DelayingPublishBuildEventService.getRequestsReceivedCount
    pub fn get_requests_received_count(&self) -> usize {
        self.requests_received.load(Ordering::SeqCst)
    }

    /// Serves the service on `127.0.0.1:0` for the rest of the process; returns its address.
    pub fn start(&self) -> std::net::SocketAddr {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("address");
        listener.set_nonblocking(true).expect("non-blocking");
        let service = self.clone();
        blaze_remote::runtime::runtime().spawn(async move {
            let listener = tokio::net::TcpListener::from_std(listener).expect("listener");
            tonic::transport::Server::builder()
                .serve_with_incoming(
                    PublishBuildEventServer::new(service),
                    tonic::transport::server::TcpIncoming::from(listener),
                )
                .await
                .expect("fake server failed");
        });
        addr
    }
}

/// `TracingMetadataUtils.fromCurrentContext()` and the handlers' checks of it: a tool invocation
/// id, a correlated invocations id, and the call's action id.
fn check_metadata<T>(request: &Request<T>, action_id: &str) -> Result<(), Status> {
    let metadata = request
        .metadata()
        .get_bin(METADATA_KEY)
        .and_then(|value| value.to_bytes().ok())
        .and_then(|bytes| RequestMetadata::decode(bytes).ok())
        .unwrap_or_default();
    if metadata.tool_invocation_id.is_empty() {
        return Err(Status::unknown("toolInvocationId is empty"));
    }
    if metadata.correlated_invocations_id.is_empty() {
        return Err(Status::unknown("correlatedInvocationsId is empty"));
    }
    if metadata.action_id != action_id {
        return Err(Status::unknown(format!(
            "actionId is {:?}, expected {action_id:?}",
            metadata.action_id
        )));
    }
    Ok(())
}

type ResponseStream =
    Pin<Box<dyn Stream<Item = Result<PublishBuildToolEventStreamResponse, Status>> + Send>>;

fn ack(request: &PublishBuildToolEventStreamRequest) -> PublishBuildToolEventStreamResponse {
    let ordered = request.ordered_build_event.clone().unwrap_or_default();
    PublishBuildToolEventStreamResponse {
        stream_id: ordered.stream_id,
        sequence_number: ordered.sequence_number,
    }
}

/// Whether the request is not the final event: its `ComponentStreamFinished` type is
/// `FINISH_TYPE_UNSPECIFIED` (also when the event is another kind).
fn is_final(request: &PublishBuildToolEventStreamRequest) -> bool {
    match request
        .ordered_build_event
        .as_ref()
        .and_then(|o| o.event.as_ref())
        .and_then(|e| e.event.as_ref())
    {
        Some(Event::ComponentStreamFinished(finished)) => {
            finished.r#type != FinishType::Unspecified as i32
        }
        _ => false,
    }
}

#[tonic::async_trait]
impl PublishBuildEvent for DelayingPublishBuildEventService {
    // Java: src/test/java/com/google/devtools/build/lib/buildeventservice/DelayingPublishBuildEventService.java:74 DelayingPublishBuildEventService.publishLifecycleEvent
    async fn publish_lifecycle_event(
        &self,
        request: Request<PublishLifecycleEventRequest>,
    ) -> Result<Response<Empty>, Status> {
        check_metadata(&request, "publish_lifecycle_event")?;
        Ok(Response::new(Empty {}))
    }

    type PublishBuildToolEventStreamStream = ResponseStream;

    // Java: src/test/java/com/google/devtools/build/lib/buildeventservice/DelayingPublishBuildEventService.java:87 DelayingPublishBuildEventService.publishBuildToolEventStream
    async fn publish_build_tool_event_stream(
        &self,
        request: Request<Streaming<PublishBuildToolEventStreamRequest>>,
    ) -> Result<Response<ResponseStream>, Status> {
        self.requests_received.fetch_add(1, Ordering::SeqCst);
        check_metadata(&request, "publish_build_tool_event_stream")?;
        let settings = self.settings.lock().clone();
        let mut requests = request.into_inner();
        let (sender, receiver) = tokio::sync::mpsc::channel(1024);
        tokio::spawn(async move {
            if let Some(message) = settings.error_message {
                erroring_stream(
                    &mut requests,
                    &sender,
                    Status::new(settings.error_code, message),
                    settings.error_early_in_stream,
                )
                .await;
            } else {
                delaying_stream(
                    &mut requests,
                    &sender,
                    settings.delay_before_closing_stream,
                    settings.delay_before_half_closing_stream,
                )
                .await;
            }
        });
        Ok(Response::new(Box::pin(ReceiverStream::new(receiver))))
    }
}

/// `ErroringPublishBuildStreamObserver`: fails the stream at the first event when
/// `error_early_in_stream`, else acks every event and fails the client's half-close.
// Java: src/test/java/com/google/devtools/build/lib/buildeventservice/DelayingPublishBuildEventService.java:135 DelayingPublishBuildEventService.ErroringPublishBuildStreamObserver
async fn erroring_stream(
    requests: &mut Streaming<PublishBuildToolEventStreamRequest>,
    sender: &tokio::sync::mpsc::Sender<Result<PublishBuildToolEventStreamResponse, Status>>,
    error: Status,
    error_early_in_stream: bool,
) {
    loop {
        match requests.message().await {
            // Java: src/test/java/com/google/devtools/build/lib/buildeventservice/DelayingPublishBuildEventService.java:155 DelayingPublishBuildEventService.ErroringPublishBuildStreamObserver.onNext
            Ok(Some(request)) => {
                if error_early_in_stream {
                    // The call is closed by the error; Java's later onNext on the closed call
                    // sends nothing.
                    let _ = sender.send(Err(error)).await;
                    return;
                }
                let _ = sender.send(Ok(ack(&request))).await;
            }
            // Java: src/test/java/com/google/devtools/build/lib/buildeventservice/DelayingPublishBuildEventService.java:171 DelayingPublishBuildEventService.ErroringPublishBuildStreamObserver.onCompleted
            Ok(None) => {
                let _ = sender.send(Err(error)).await;
                return;
            }
            // Java: src/test/java/com/google/devtools/build/lib/buildeventservice/DelayingPublishBuildEventService.java:168 DelayingPublishBuildEventService.ErroringPublishBuildStreamObserver.onError
            Err(_) => return,
        }
    }
}

/// `DelayingPublishBuildStreamObserver`: acks the previous event of each non-final event; on the
/// final event sleeps `delay_before_half_closing_stream` and acks all; after the client's
/// half-close (with nothing left to ack) sleeps `delay_before_closing_stream` and completes.
// Java: src/test/java/com/google/devtools/build/lib/buildeventservice/DelayingPublishBuildEventService.java:180 DelayingPublishBuildEventService.DelayingPublishBuildStreamObserver
async fn delaying_stream(
    requests: &mut Streaming<PublishBuildToolEventStreamRequest>,
    sender: &tokio::sync::mpsc::Sender<Result<PublishBuildToolEventStreamResponse, Status>>,
    delay_before_closing_stream: Duration,
    delay_before_half_closing_stream: Duration,
) {
    let mut unacked: BTreeSet<i64> = BTreeSet::new();
    loop {
        match requests.message().await {
            // Java: src/test/java/com/google/devtools/build/lib/buildeventservice/DelayingPublishBuildEventService.java:218 DelayingPublishBuildEventService.DelayingPublishBuildStreamObserver.onNext
            Ok(Some(request)) => {
                let seq = request
                    .ordered_build_event
                    .as_ref()
                    .map(|o| o.sequence_number)
                    .unwrap_or(0);
                if !unacked.insert(seq) {
                    continue; // dupe, ignore
                }
                let mut to_ack = Vec::new();
                if !is_final(&request) {
                    if unacked.len() > 1 {
                        to_ack.push(unacked.pop_first().unwrap());
                    }
                } else {
                    tokio::time::sleep(delay_before_half_closing_stream).await;
                    while let Some(s) = unacked.pop_first() {
                        to_ack.push(s);
                    }
                }
                for s in to_ack {
                    let mut response = ack(&request);
                    response.sequence_number = s;
                    let _ = sender.send(Ok(response)).await;
                }
            }
            // Java: src/test/java/com/google/devtools/build/lib/buildeventservice/DelayingPublishBuildEventService.java:261 DelayingPublishBuildEventService.DelayingPublishBuildStreamObserver.onCompleted
            Ok(None) => {
                tokio::time::sleep(delay_before_closing_stream).await;
                // Dropping the sender ends the responses: onCompleted.
                return;
            }
            // Java: src/test/java/com/google/devtools/build/lib/buildeventservice/DelayingPublishBuildEventService.java:255 DelayingPublishBuildEventService.DelayingPublishBuildStreamObserver.onError
            Err(_) => return,
        }
    }
}
