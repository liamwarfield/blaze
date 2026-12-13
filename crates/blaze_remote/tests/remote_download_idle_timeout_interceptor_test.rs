#![allow(clippy::field_reassign_with_default)]
//! Port of
//! `src/test/java/com/google/devtools/build/lib/remote/RemoteDownloadIdleTimeoutInterceptorTest.java`.
//!
//! The tests of the call's bookkeeping drive the interceptor's `IdleTimeoutCall` directly, with
//! a recording scheduler and a controlled clock, as the Java tests do. The tests whose
//! behaviour is observable through a real call run against a fake ByteStream server on
//! localhost (`util::grpc_server`) with real time.
//!
//! Java's `FakeClientCall.cancelled` (the interceptor cancelled the call) is observed here as
//! the server seeing its call go away (`hanging_response_stream`'s `cancelled` flag); Java's
//! listener `onClose(status)` is observed through a channel-level `ClientInterceptor`.

mod util;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::time::Duration;

use blaze_remote::grpc::channel::java_duration_to_string;
use blaze_remote::grpc::{
    CallListener, CallOptions, ClientInterceptor, Method, ReferenceCountedChannel, methods,
};
use blaze_remote::reapi::bytestream::{ReadRequest, ReadResponse, WriteRequest, WriteResponse};
use blaze_remote::reapi::{Digest, GetTreeRequest, GetTreeResponse};
use blaze_remote::remote_download_idle_timeout_interceptor::{
    CancelDelegate, RemoteDownloadIdleTimeoutInterceptor,
};
use blaze_remote::util::scheduled_executor::{
    ScheduledExecutorService, ScheduledFuture, ScheduledTask,
};
use futures::StreamExt;
use futures::future::BoxFuture;
use parking_lot::Mutex;
use tonic::metadata::MetadataMap;

use util::grpc_server::{
    FakeByteStream, FakeContentAddressableStorage, FakeServer, hanging_response_stream,
    read_response,
};

type WriteFuture = BoxFuture<'static, Result<WriteResponse, tonic::Status>>;

/// The statuses a call's listener was closed with (Java: the `onClose` override of the test
/// listener), per method.
#[derive(Clone, Default)]
struct ClosedStatuses {
    closed: Arc<Mutex<Vec<(Method, tonic::Code, String)>>>,
}

struct ClosedStatusListener {
    method: Method,
    closed: Arc<Mutex<Vec<(Method, tonic::Code, String)>>>,
}

impl CallListener for ClosedStatusListener {
    fn on_close(&mut self, status: &tonic::Status) {
        self.closed
            .lock()
            .push((self.method, status.code(), status.message().to_string()));
    }
}

impl ClientInterceptor for ClosedStatuses {
    fn intercept_call(
        &self,
        method: &Method,
        _headers: &mut MetadataMap,
    ) -> Option<Box<dyn CallListener>> {
        Some(Box::new(ClosedStatusListener {
            method: *method,
            closed: self.closed.clone(),
        }))
    }
}

impl ClosedStatuses {
    fn get(&self) -> Vec<(Method, tonic::Code, String)> {
        self.closed.lock().clone()
    }
}

/// A channel to `server` with the download idle timeout and the close recorder.
fn channel_with_idle_timeout(
    server: &FakeServer,
    closed: &ClosedStatuses,
    timeout: Duration,
) -> ReferenceCountedChannel {
    let interceptor: Arc<dyn ClientInterceptor> = Arc::new(closed.clone());
    server
        .channel(vec![interceptor], None)
        .with_download_idle_timeout(timeout)
}

/// Reads every message of a `ByteStream.Read` call.
async fn read_all(channel: &ReferenceCountedChannel) -> Result<Vec<ReadResponse>, tonic::Status> {
    let mut stream = channel
        .server_streaming::<ReadRequest, ReadResponse>(
            methods::READ,
            ReadRequest::default(),
            CallOptions::new(),
        )
        .await?;
    let mut responses = Vec::new();
    while let Some(response) = stream.message().await? {
        responses.push(response);
    }
    Ok(responses)
}

/// Waits (up to 10s) until the server saw its call go away.
async fn await_cancelled(cancelled: &AtomicBool) -> bool {
    for _ in 0..200 {
        if cancelled.load(Ordering::SeqCst) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    cancelled.load(Ordering::SeqCst)
}

/// A server stream that sends `items` with `delay` before each one, then completes.
fn delayed_stream<T: Send + 'static>(
    items: Vec<T>,
    delay: Duration,
) -> util::grpc_server::ResponseStream<T> {
    Box::pin(futures::stream::iter(items).then(move |item| async move {
        tokio::time::sleep(delay).await;
        Ok::<T, tonic::Status>(item)
    }))
}

#[test]
fn byte_stream_write_does_not_schedule_timeout() {
    // ByteStream.Write is an upload RPC, so it must not inherit the download idle timeout even
    // though it belongs to the same gRPC service as ByteStream.Read.
    //
    // PORT: Java verifies the scheduler is never asked; here the server answers the Write only
    // after twice the idle timeout, and the call must still succeed.
    let timeout = Duration::from_secs(1);
    let mut server = FakeServer::new();
    server.service_registry.add_byte_stream(FakeByteStream {
        write: Some(Box::new(
            move |request: tonic::Request<tonic::Streaming<WriteRequest>>| -> WriteFuture {
                Box::pin(async move {
                    let mut requests = request.into_inner();
                    while let Some(r) = requests.next().await {
                        r?;
                    }
                    tokio::time::sleep(timeout * 2).await;
                    Ok(WriteResponse { committed_size: 0 })
                })
            },
        )),
        ..Default::default()
    });
    server.start();
    let closed = ClosedStatuses::default();
    let channel = channel_with_idle_timeout(&server, &closed, timeout);

    let result = blaze_remote::runtime::block_on(
        channel.client_streaming::<WriteRequest, WriteResponse, _>(
            methods::WRITE,
            futures::stream::iter(vec![WriteRequest::default()]),
            CallOptions::new(),
        ),
    );

    assert_eq!(result.unwrap(), WriteResponse { committed_size: 0 });
    assert_eq!(
        closed.get(),
        vec![(methods::WRITE, tonic::Code::Ok, String::new())]
    );
}

#[test]
fn byte_stream_read_cancels_when_idle_timeout_fires() {
    // A ByteStream.Read with no response activity for the full timeout should be canceled so the
    // cache client can retry it rather than waiting forever.
    //
    // PORT: Java uses a 3s timeout on a fake clock and asserts the scheduled delay
    // (`delaysNanos == [3s]`); here the timeout is 1s of real time and the scheduler is not
    // observable.
    let timeout = Duration::from_secs(1);
    let cancelled = Arc::new(AtomicBool::new(false));
    let mut server = FakeServer::new();
    {
        let cancelled = cancelled.clone();
        server.service_registry.add_byte_stream(FakeByteStream {
            read: Some(Box::new(move |_: tonic::Request<ReadRequest>| {
                hanging_response_stream(vec![], cancelled.clone())
            })),
            ..Default::default()
        });
    }
    server.start();
    let closed = ClosedStatuses::default();
    let channel = channel_with_idle_timeout(&server, &closed, timeout);

    let (result, server_cancelled) = blaze_remote::runtime::block_on(async {
        let result = read_all(&channel).await;
        (result, await_cancelled(&cancelled).await)
    });

    let status = result.unwrap_err();
    assert!(server_cancelled, "the Read call was not cancelled");
    assert_eq!(
        status.message(),
        "Remote download idle timeout exceeded after PT1S for google.bytestream.ByteStream/Read"
    );
    assert_eq!(status.code(), tonic::Code::DeadlineExceeded);
    // ClientCall.cancel normally closes the listener with CANCELLED. The interceptor translates
    // its own timeout-driven close so retry classification sees DEADLINE_EXCEEDED instead.
    let closed = closed.get();
    assert_eq!(closed.len(), 1, "{closed:?}");
    assert_eq!(closed[0].0, methods::READ);
    assert_eq!(closed[0].1, tonic::Code::DeadlineExceeded);
}

/// `ScheduledTasks` of the Java test: a scheduler that records each task, its delay and its
/// future (whose `cancel(false)` calls are recorded) and runs nothing by itself.
#[derive(Clone, Default)]
struct ScheduledTasks {
    inner: Arc<Mutex<ScheduledTasksInner>>,
}

#[derive(Default)]
struct ScheduledTasksInner {
    tasks: Vec<Option<ScheduledTask>>,
    delays_nanos: Vec<i64>,
    futures: Vec<Arc<RecordingFuture>>,
}

#[derive(Default)]
struct RecordingFuture {
    cancel_calls: Mutex<Vec<bool>>,
}

impl ScheduledFuture for RecordingFuture {
    fn cancel(&self, may_interrupt_if_running: bool) -> bool {
        self.cancel_calls.lock().push(may_interrupt_if_running);
        true
    }
}

impl ScheduledExecutorService for ScheduledTasks {
    fn schedule(
        &self,
        command: ScheduledTask,
        delay_nanos: i64,
    ) -> Result<Arc<dyn ScheduledFuture>, String> {
        let future = Arc::new(RecordingFuture::default());
        let mut inner = self.inner.lock();
        inner.tasks.push(Some(command));
        inner.delays_nanos.push(delay_nanos);
        inner.futures.push(future.clone());
        Ok(future)
    }
}

impl ScheduledTasks {
    fn task_count(&self) -> usize {
        self.inner.lock().tasks.len()
    }

    /// `scheduledTasks.tasks.get(i).run()`.
    fn run_task(&self, i: usize) {
        let task = self.inner.lock().tasks[i].take().expect("a task runs once");
        task();
    }

    fn future(&self, i: usize) -> Arc<RecordingFuture> {
        self.inner.lock().futures[i].clone()
    }

    fn delays_nanos(&self) -> Vec<i64> {
        self.inner.lock().delays_nanos.clone()
    }
}

/// `FakeClientCall`: records whether the interceptor cancelled the call.
#[derive(Clone, Default)]
struct FakeDelegate {
    cancelled: Arc<AtomicBool>,
}

impl FakeDelegate {
    fn cancel_delegate(&self) -> CancelDelegate {
        let cancelled = self.cancelled.clone();
        Box::new(move |_message: &str, _cause: tonic::Status| {
            cancelled.store(true, Ordering::SeqCst);
        })
    }
}

fn seconds_nanos(seconds: i64) -> i64 {
    Duration::from_secs(seconds as u64).as_nanos() as i64
}

#[test]
fn byte_stream_read_defers_timeout_without_queueing_tasks_for_each_message() {
    // Activity should only move the monotonic deadline. Replacing the scheduled task for every
    // message would retain canceled tasks in the shared scheduler and grow its queue.
    let delegate = FakeDelegate::default();
    let scheduled_tasks = ScheduledTasks::default();
    let nano_time = Arc::new(AtomicI64::new(0));
    let clock = nano_time.clone();
    let interceptor = RemoteDownloadIdleTimeoutInterceptor::with_nano_time(
        Duration::from_secs(3),
        Arc::new(scheduled_tasks.clone()),
        Arc::new(move || clock.load(Ordering::SeqCst)),
    );
    let mut responses = Vec::new();

    let call = interceptor
        .intercept_call(&methods::READ, delegate.cancel_delegate())
        .expect("ByteStream.Read is intercepted");
    call.start(|| {}).unwrap();
    let first_timeout = scheduled_tasks.future(0);

    // The request at t=1 and response at t=2 move the deadline to t=5, but the original task for
    // t=3 remains the only task in the scheduler.
    nano_time.store(seconds_nanos(1), Ordering::SeqCst);
    call.send_message(|| {}).unwrap();

    nano_time.store(seconds_nanos(2), Ordering::SeqCst);
    let response = ReadResponse::default();
    call.on_message(|| responses.push(response.clone()))
        .unwrap();

    assert_eq!(scheduled_tasks.task_count(), 1);
    // When the original task runs at t=3, it observes two seconds of remaining idle time and
    // schedules exactly one successor. Closing the call cancels that successor.
    nano_time.store(seconds_nanos(3), Ordering::SeqCst);
    scheduled_tasks.run_task(0);
    let deferred_timeout = scheduled_tasks.future(1);
    let _ = call.on_close(tonic::Status::ok(""));

    // verify(firstTimeout, never()).cancel(false); verify(deferredTimeout).cancel(false);
    assert!(first_timeout.cancel_calls.lock().is_empty());
    assert_eq!(*deferred_timeout.cancel_calls.lock(), vec![false]);
    assert_eq!(scheduled_tasks.task_count(), 2);
    assert_eq!(
        scheduled_tasks.delays_nanos(),
        vec![seconds_nanos(3), seconds_nanos(2)]
    );
    assert_eq!(responses, vec![response]);
    assert!(!delegate.cancelled.load(Ordering::SeqCst));
}

/// A scheduler whose `schedule` throws `RuntimeException("reset failed")`.
struct FailingScheduler;

impl ScheduledExecutorService for FailingScheduler {
    fn schedule(
        &self,
        _command: ScheduledTask,
        _delay_nanos: i64,
    ) -> Result<Arc<dyn ScheduledFuture>, String> {
        Err("reset failed".to_string())
    }
}

#[test]
fn byte_stream_read_forwards_callbacks_when_reset_timeout_fails() {
    // Timeout bookkeeping is secondary to the gRPC call. Make every attempt to schedule the
    // timeout fail, then verify the request and response still cross the interceptor boundary.
    let delegate = FakeDelegate::default();
    let interceptor = RemoteDownloadIdleTimeoutInterceptor::new(
        Duration::from_secs(3),
        Arc::new(FailingScheduler),
    );
    let mut sent_messages = Vec::new();
    let mut responses = Vec::new();

    let call = interceptor
        .intercept_call(&methods::READ, delegate.cancel_delegate())
        .expect("ByteStream.Read is intercepted");
    // start() installs the wrapped listener before the initial timeout reset fails.
    let mut started = false;
    assert_eq!(
        call.start(|| started = true),
        Err("reset failed".to_string())
    );
    assert!(started);

    let request = ReadRequest::default();
    // sendMessage() resets before forwarding, so the finally block is what preserves the request.
    assert_eq!(
        call.send_message(|| sent_messages.push(request.clone())),
        Err("reset failed".to_string())
    );

    let response = ReadResponse::default();
    // onMessage() follows the same rule: surface the reset failure without swallowing the data.
    assert_eq!(
        call.on_message(|| responses.push(response.clone())),
        Err("reset failed".to_string())
    );

    assert_eq!(sent_messages, vec![request]);
    assert_eq!(responses, vec![response]);
}

// not a Java test
#[test]
fn byte_stream_read_cancels_when_stalled_after_first_chunk() {
    // The idle timeout runs between messages too: one chunk, then no activity.
    let timeout = Duration::from_secs(1);
    let cancelled = Arc::new(AtomicBool::new(false));
    let mut server = FakeServer::new();
    {
        let cancelled = cancelled.clone();
        server.service_registry.add_byte_stream(FakeByteStream {
            read: Some(Box::new(move |_: tonic::Request<ReadRequest>| {
                hanging_response_stream(vec![Ok(read_response("abc"))], cancelled.clone())
            })),
            ..Default::default()
        });
    }
    server.start();
    let closed = ClosedStatuses::default();
    let channel = channel_with_idle_timeout(&server, &closed, timeout);

    let (first, rest, server_cancelled) = blaze_remote::runtime::block_on(async {
        let mut stream = channel
            .server_streaming::<ReadRequest, ReadResponse>(
                methods::READ,
                ReadRequest::default(),
                CallOptions::new(),
            )
            .await
            .unwrap();
        let first = stream.message().await;
        let rest = stream.message().await;
        drop(stream);
        (first, rest, await_cancelled(&cancelled).await)
    });

    assert_eq!(first.unwrap(), Some(read_response("abc")));
    let status = rest.unwrap_err();
    assert_eq!(status.code(), tonic::Code::DeadlineExceeded);
    assert_eq!(
        status.message(),
        "Remote download idle timeout exceeded after PT1S for google.bytestream.ByteStream/Read"
    );
    assert!(server_cancelled, "the Read call was not cancelled");
    let closed = closed.get();
    assert_eq!(closed.len(), 1, "{closed:?}");
    assert_eq!(closed[0].1, tonic::Code::DeadlineExceeded);
}

// not a Java test
#[test]
fn byte_stream_read_activity_defers_timeout() {
    // The observable half of byteStreamRead_defersTimeoutWithoutQueueingTasksForEachMessage:
    // a Read that keeps sending more often than the idle timeout is not cancelled, even when
    // the whole call takes longer than the timeout.
    let timeout = Duration::from_secs(1);
    let mut server = FakeServer::new();
    server.service_registry.add_byte_stream(FakeByteStream {
        read: Some(Box::new(|_: tonic::Request<ReadRequest>| {
            delayed_stream(
                vec![
                    read_response("a"),
                    read_response("b"),
                    read_response("c"),
                    read_response("d"),
                    read_response("e"),
                ],
                Duration::from_millis(400),
            )
        })),
        ..Default::default()
    });
    server.start();
    let closed = ClosedStatuses::default();
    let channel = channel_with_idle_timeout(&server, &closed, timeout);

    let responses = blaze_remote::runtime::block_on(read_all(&channel)).unwrap();

    assert_eq!(
        responses,
        vec![
            read_response("a"),
            read_response("b"),
            read_response("c"),
            read_response("d"),
            read_response("e"),
        ]
    );
    assert_eq!(
        closed.get(),
        vec![(methods::READ, tonic::Code::Ok, String::new())]
    );
}

// not a Java test
#[test]
fn other_streaming_methods_do_not_get_idle_timeout() {
    // Only ByteStream.Read gets the timeout: a GetTree stream that pauses longer than the idle
    // timeout between messages completes.
    let timeout = Duration::from_millis(500);
    let response = GetTreeResponse {
        next_page_token: "token".to_string(),
        ..Default::default()
    };
    let mut server = FakeServer::new();
    {
        let response = response.clone();
        server
            .service_registry
            .add_content_addressable_storage(FakeContentAddressableStorage {
                get_tree: Some(Box::new(move |_: tonic::Request<GetTreeRequest>| {
                    delayed_stream(vec![response.clone()], timeout * 3)
                })),
                ..Default::default()
            });
    }
    server.start();
    let closed = ClosedStatuses::default();
    let channel = channel_with_idle_timeout(&server, &closed, timeout);

    let responses = blaze_remote::runtime::block_on(async {
        let mut stream = channel
            .server_streaming::<GetTreeRequest, GetTreeResponse>(
                methods::GET_TREE,
                GetTreeRequest {
                    root_digest: Some(Digest::default()),
                    ..Default::default()
                },
                CallOptions::new(),
            )
            .await?;
        let mut responses = Vec::new();
        while let Some(r) = stream.message().await? {
            responses.push(r);
        }
        Ok::<_, tonic::Status>(responses)
    })
    .unwrap();

    assert_eq!(responses, vec![response]);
    assert_eq!(
        closed.get(),
        vec![(methods::GET_TREE, tonic::Code::Ok, String::new())]
    );
}

// ---------------------------------------------------------------------------
// java.time.Duration.toString(), as the idle timeout message uses it
// ---------------------------------------------------------------------------

// not a Java test
#[test]
fn java_duration_to_string_zero() {
    // Duration.ZERO.toString()
    assert_eq!(java_duration_to_string(Duration::ZERO), "PT0S");
}

// not a Java test
#[test]
fn java_duration_to_string_whole_minute() {
    // Duration.ofMinutes(1).toString()
    assert_eq!(java_duration_to_string(Duration::from_secs(60)), "PT1M");
}

// not a Java test
#[test]
fn java_duration_to_string_whole_hour() {
    // Duration.ofHours(1).toString()
    assert_eq!(java_duration_to_string(Duration::from_secs(3600)), "PT1H");
}

// not a Java test
#[test]
fn java_duration_to_string_minute_and_second() {
    // Duration.ofSeconds(61).toString()
    assert_eq!(java_duration_to_string(Duration::from_secs(61)), "PT1M1S");
}

// not a Java test
#[test]
fn java_duration_to_string_fraction_of_second() {
    // Duration.ofMillis(500).toString()
    assert_eq!(
        java_duration_to_string(Duration::from_millis(500)),
        "PT0.5S"
    );
}

// not a Java test
#[test]
fn java_duration_to_string_hours_minutes_seconds_millis() {
    // The JDK's documented example: "PT8H6M12.345S".
    let d = Duration::from_secs(8 * 3600 + 6 * 60 + 12) + Duration::from_millis(345);
    assert_eq!(java_duration_to_string(d), "PT8H6M12.345S");
}
