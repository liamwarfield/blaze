//! Port of `FileTransport`, `TextFormatFileTransport`, `JsonFormatFileTransport` and
//! `BinaryFormatFileTransport`.

use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;

use blaze_optdefs::misc::build_event_context::OutputGroupFileMode;
use blaze_optdefs::misc::build_event_protocol_options::{
    BuildEventProtocolOptions, OutputGroupFileModes,
};
use blaze_optdefs::misc::build_event_service_options::BesUploadMode;
use blaze_protos::JavaMessage;
use blaze_protos::build_event_stream as bes;
use blaze_protos::json::{JsonFormat, Printer, TypeRegistry};
use blaze_protos::tools::protos::SpawnExec;
use parking_lot::Mutex;

use crate::buildeventstream::artifact_uploader::{
    BuildEventArtifactUploader, PathConverterFuture, UploadFailure,
};
use crate::buildeventstream::build_event::{BuildEvent, Interrupted};
use crate::buildeventstream::build_event_context::{
    ArtifactGroupNamer, BuildEventContext, PathConverter,
};
use crate::buildeventstream::transport::{BuildEventTransport, CloseFuture, TransportCloseError};

/// How a file transport serializes one event.
pub trait SerializeEvent: Send + Sync {
    // Java: com/google/devtools/build/lib/buildeventstream/transports/FileTransport.java:271 FileTransport.serializeEvent
    fn serialize_event(&self, build_event: &bes::BuildEvent) -> Vec<u8>;
}

struct WriterState {
    out: Option<Box<dyn Write + Send>>,
    /// The first write failure; the remaining writes are dropped (`exitFailure`).
    failure: Option<TransportCloseError>,
}

/// What the transport shares with its `bep-local-writer` thread.
struct Shared<S: SerializeEvent> {
    options: Arc<BuildEventProtocolOptions>,
    uploader: Arc<dyn BuildEventArtifactUploader>,
    writer: Mutex<WriterState>,
    /// `closeNow`'s `pendingWrites.clear()`: the writer thread drops the entries it takes after
    /// this is set and ends at once.
    pending_writes_cleared: AtomicBool,
    namer: Arc<dyn ArtifactGroupNamer>,
    serializer: S,
}

/// An entry of `SequentialWriter.pendingWrites`: the event and the future of its path converter
/// (Java queues the future of the event's proto, `Futures.transform` of the converter future);
/// `None` is `CLOSE_EVENT_FUTURE`.
type PendingWrite = Option<(Arc<dyn BuildEvent>, PathConverterFuture)>;

/// `SequentialWriter`'s `bep-local-writer` thread: waits for each event's uploads, in send order,
/// and writes the event.
// Java: com/google/devtools/build/lib/buildeventstream/transports/FileTransport.java:93 FileTransport.SequentialWriter
struct SequentialWriter {
    pending_writes: mpsc::Sender<PendingWrite>,
    /// `closeFuture`: completed by the writer thread when it ends.
    close_future: CloseFuture,
}

/// Non-blocking file transport.
///
/// Implementors of this class need to implement [`SerializeEvent`], which serializes a build
/// event to bytes.
///
/// PORT: Java converts each event to its proto once the event's uploads are done and hands the
/// bytes to a `bep-local-writer` thread (`SequentialWriter`). While every upload future is
/// already complete when it is returned and the uploader is not slow (the local uploader), the
/// proto is converted and written on the sending thread, under a lock, in send order; the bytes
/// are the same. From the first event whose upload is still pending, or from the start for an
/// uploader that may be slow (the ByteStream uploader of a remote cache), a `bep-local-writer`
/// thread waits for each event's uploads in send order and writes the events, as Java's does.
/// The periodic flush (`EXPERIMENTAL_BEP_FILE_FLUSH_MILLIS`) is replaced by a flush after each
/// event.
// Java: com/google/devtools/build/lib/buildeventstream/transports/FileTransport.java:64 FileTransport
pub struct FileTransport<S: SerializeEvent + 'static> {
    shared: Arc<Shared<S>>,
    /// `writer.isClosed`.
    is_closed: AtomicBool,
    /// The writer thread, once one is needed. The lock also orders the sends.
    sequential_writer: Mutex<Option<SequentialWriter>>,
    /// The close future of a transport that never needed a writer thread.
    close_future: Mutex<Option<CloseFuture>>,
    bes_upload_mode: BesUploadMode,
    name: &'static str,
}

impl<S: SerializeEvent + 'static> FileTransport<S> {
    // Java: com/google/devtools/build/lib/buildeventstream/transports/FileTransport.java:78 FileTransport.<init>
    fn create(
        output_stream: Box<dyn Write + Send>,
        options: Arc<BuildEventProtocolOptions>,
        uploader: Arc<dyn BuildEventArtifactUploader>,
        namer: Arc<dyn ArtifactGroupNamer>,
        bes_upload_mode: BesUploadMode,
        serializer: S,
        name: &'static str,
    ) -> Self {
        let shared = Arc::new(Shared {
            options,
            uploader,
            writer: Mutex::new(WriterState {
                out: Some(output_stream),
                failure: None,
            }),
            pending_writes_cleared: AtomicBool::new(false),
            namer,
            serializer,
        });
        FileTransport {
            shared,
            is_closed: AtomicBool::new(false),
            sequential_writer: Mutex::new(None),
            close_future: Mutex::new(None),
            bes_upload_mode,
            name,
        }
    }

    /// Starts the `bep-local-writer` thread.
    // Java: com/google/devtools/build/lib/buildeventstream/transports/FileTransport.java:118 SequentialWriter.<init>
    fn start_sequential_writer(shared: &Arc<Shared<S>>) -> SequentialWriter {
        let (sender, receiver) = mpsc::channel::<PendingWrite>();
        let thread_shared = shared.clone();
        let close_future = CloseFuture::create();
        let thread_close_future = close_future.clone();
        // The thread is not joined: callers wait for the close future (Java's `closeFuture`),
        // which the thread completes when it ends (`finally { ... closeFuture.set(null) }`, or
        // `closeFuture.setException(e.getCause())` for a RuntimeException or Error).
        std::thread::Builder::new()
            .name("bep-local-writer".to_string())
            .spawn(move || {
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    Self::run(&thread_shared, &receiver)
                })) {
                    Ok(()) => thread_close_future.set(Self::close_result(&thread_shared)),
                    Err(payload) => thread_close_future.set_panicked(payload),
                }
            })
            .expect("failed to start the bep-local-writer thread");
        SequentialWriter {
            pending_writes: sender,
            close_future,
        }
    }

    // Java: com/google/devtools/build/lib/buildeventstream/transports/FileTransport.java:283 FileTransport.asStreamProto
    fn as_stream_proto(
        shared: &Shared<S>,
        event: &dyn BuildEvent,
        converter: Box<dyn PathConverter>,
    ) -> Option<bes::BuildEvent> {
        // Remote uploads are already resolved (see BuildEvent::remote_uploads).
        let context = FileTransportContext {
            path_converter: converter,
            namer: shared.namer.as_ref(),
            options: &shared.options,
            output_group_modes: shared.options.get_output_group_file_modes_mapping(),
        };
        // An interrupted conversion yields null, which the writer skips.
        match event.as_stream_proto(&context) {
            Ok(proto) => Some(proto),
            Err(Interrupted) => {
                // Java: com/google/devtools/build/lib/buildeventstream/transports/FileTransport.java:321 FileTransport.asStreamProto
                blaze_util::thread_interrupt::interrupt_current();
                None
            }
        }
    }

    /// Writes one event whose uploads are done; a failed upload ends the writer (`exitFailure`).
    fn write_event(
        shared: &Shared<S>,
        event: &dyn BuildEvent,
        converter: Result<Box<dyn PathConverter>, UploadFailure>,
    ) {
        // Futures.allAsList(converterFuture, remoteUploads): a failed remote upload fails the
        // event as a failed local upload does (ExecutionException, BES_FILE_WRITE_IO_ERROR).
        let converter = match converter {
            Ok(_) if event.remote_upload_failure().is_some() => {
                let mut state = shared.writer.lock();
                // ExecutionException.getMessage(): the IOException's toString().
                let e_message = format!(
                    "java.io.IOException: {}",
                    event.remote_upload_failure().expect("checked")
                );
                Self::exit_failure_with(
                    &mut state,
                    format!("java.util.concurrent.ExecutionException: {e_message}"),
                    e_message,
                    "BES_FILE_WRITE_IO_ERROR",
                );
                return;
            }
            Ok(converter) => converter,
            Err(failure) => {
                let mut state = shared.writer.lock();
                let e_message = failure.get_message();
                Self::exit_failure_with(
                    &mut state,
                    match failure {
                        // `buildEventF.get()` throws the CancellationException itself.
                        UploadFailure::Cancelled => {
                            format!("java.util.concurrent.CancellationException: {e_message}")
                        }
                        UploadFailure::Failed(_) => {
                            format!("java.util.concurrent.ExecutionException: {e_message}")
                        }
                    },
                    e_message,
                    match failure {
                        UploadFailure::Cancelled => "BES_FILE_WRITE_CANCELED",
                        UploadFailure::Failed(_) => "BES_FILE_WRITE_IO_ERROR",
                    },
                );
                return;
            }
        };
        let Some(proto) = Self::as_stream_proto(shared, event, converter) else {
            return;
        };
        let serialized = shared.serializer.serialize_event(&proto);
        let mut state = shared.writer.lock();
        let result = match state.out.as_mut() {
            None => return,
            Some(out) => out.write_all(&serialized).and_then(|()| out.flush()),
        };
        if let Err(e) = result {
            Self::exit_failure(&mut state, &e);
        }
    }

    /// The `bep-local-writer` thread: writes the pending events in order until the close entry.
    // Java: com/google/devtools/build/lib/buildeventstream/transports/FileTransport.java:131 SequentialWriter.run
    fn run(shared: &Shared<S>, pending_writes: &mpsc::Receiver<PendingWrite>) {
        // A disconnected queue (the transport was dropped) closes as CLOSE_EVENT_FUTURE does.
        while let Ok(Some((event, converter))) = pending_writes.recv() {
            if shared.pending_writes_cleared.load(Ordering::SeqCst) {
                // closeNow cleared the queue and put the close entry.
                break;
            }
            if shared.writer.lock().out.is_none() {
                // exitFailure cleared the queue and ended the loop; later events are dropped.
                continue;
            }
            Self::write_event(shared, event.as_ref(), converter.get());
        }
        Self::close_output(shared);
    }

    /// Ends the writer thread without writing the events still queued, unless the close future is
    /// done.
    ///
    /// PORT: its one caller here is the cancel listener of `close`, which runs once the future is
    /// cancelled, so the guard returns (a cancelled future is done, in Guava as here; the
    /// listener at the pin sees `isCancelled()` and `isDone()` both true, shown with the pin's
    /// Guava by `scripts/closefuture-probe`, output in
    /// ~/.cache/blaze/work/sweep-2/probe-closenow/output.txt): the queued events are still
    /// written. The other caller, the interrupted `put` in `close`, cannot happen (see
    /// `send_build_event`).
    // Java: com/google/devtools/build/lib/buildeventstream/transports/FileTransport.java:213 SequentialWriter.closeNow
    fn close_now(
        shared: &Shared<S>,
        pending_writes: &mpsc::Sender<PendingWrite>,
        close_future: &CloseFuture,
    ) {
        if close_future.is_done() {
            return;
        }
        // pendingWrites.clear(); pendingWrites.put(CLOSE_EVENT_FUTURE)
        shared.pending_writes_cleared.store(true, Ordering::SeqCst);
        let _ = pending_writes.send(None);
    }

    /// What the close future completes with: the failure `exitFailure` recorded, if any.
    fn close_result(shared: &Shared<S>) -> Result<(), TransportCloseError> {
        match &shared.writer.lock().failure {
            Some(f) => Err(f.clone()),
            None => Ok(()),
        }
    }

    /// The `finally` of `SequentialWriter.run`: flush and close the stream, release the
    /// uploader.
    fn close_output(shared: &Shared<S>) {
        let mut state = shared.writer.lock();
        if let Some(mut out) = state.out.take()
            && let Err(e) = out.flush()
        {
            // Java: com/google/devtools/build/lib/buildeventstream/transports/FileTransport.java:164 SequentialWriter.run
            blaze_util::server_logger::severe(
                SEQUENTIAL_WRITER_CLASS,
                "run",
                "Failed to close BEP file output stream.",
                Some(&format!(
                    "java.io.IOException: {}",
                    blaze_util::io::io_exception_message(&e)
                )),
            );
        }
        drop(state);
        shared.uploader.release();
    }

    /// `exitFailure(e)` for a write's `IOException`: its `getMessage()` is the OS error's text
    /// alone (`blaze_util::io::io_exception_message`).
    // Java: com/google/devtools/build/lib/buildeventstream/transports/FileTransport.java:173 SequentialWriter.exitFailure
    fn exit_failure(state: &mut WriterState, e: &std::io::Error) {
        let e_message = blaze_util::io::io_exception_message(e);
        Self::exit_failure_with(
            state,
            format!("java.io.IOException: {e_message}"),
            e_message,
            "BES_FILE_WRITE_IO_ERROR",
        );
    }

    /// `exitFailure(e)` with `e.toString()` (the cause of the log record), `e.getMessage()` and
    /// the code `getBuildProgressCode(e)` gives.
    // Java: com/google/devtools/build/lib/buildeventstream/transports/FileTransport.java:173 SequentialWriter.exitFailure
    fn exit_failure_with(
        state: &mut WriterState,
        e_to_string: String,
        e_message: String,
        code: &'static str,
    ) {
        let message = format!("Unable to write all BEP events to file due to '{e_message}'");
        // Java: com/google/devtools/build/lib/buildeventstream/transports/FileTransport.java:193 SequentialWriter.exitFailure
        blaze_util::server_logger::severe(
            SEQUENTIAL_WRITER_CLASS,
            "exitFailure",
            &message,
            Some(&e_to_string),
        );
        state.failure = Some(TransportCloseError { message, code });
        state.out = None;
    }
}

/// The log site class of `SequentialWriter`'s records (`GoogleLogger.forEnclosingClass()` of
/// `FileTransport`, called from the nested class).
const SEQUENTIAL_WRITER_CLASS: &str =
    "com.google.devtools.build.lib.buildeventstream.transports.FileTransport$SequentialWriter";

struct FileTransportContext<'a> {
    path_converter: Box<dyn PathConverter>,
    namer: &'a dyn ArtifactGroupNamer,
    options: &'a BuildEventProtocolOptions,
    output_group_modes: OutputGroupFileModes,
}

impl BuildEventContext for FileTransportContext<'_> {
    fn path_converter(&self) -> &dyn PathConverter {
        self.path_converter.as_ref()
    }
    fn artifact_group_namer(&self) -> &dyn ArtifactGroupNamer {
        self.namer
    }
    fn get_options(&self) -> &BuildEventProtocolOptions {
        self.options
    }
    fn get_file_mode_for_output_group(&self, output_group: &str) -> OutputGroupFileMode {
        self.output_group_modes.get_mode(output_group)
    }
}

impl<S: SerializeEvent + 'static> BuildEventTransport for FileTransport<S> {
    fn name(&self) -> String {
        self.name.to_string()
    }

    // Java: com/google/devtools/build/lib/buildeventstream/transports/FileTransport.java:257 FileTransport.sendBuildEvent
    // PORT: skipped, not reachable at the pin: pendingWrites is a LinkedBlockingDeque with no bound (FileTransport.java:110-111), so put never waits (nothing to interrupt) and add never returns false; the records at :221, :245 and :263: SequentialWriter.closeNow, SequentialWriter.close, FileTransport.sendBuildEvent
    // PORT: skipped, no timeoutExecutor in the port (remote uploads are resolved values), so nothing rejects a task after shutdown; the record at :267: FileTransport.sendBuildEvent
    fn send_build_event(&self, event: &Arc<dyn BuildEvent>) {
        if self.is_closed.load(Ordering::SeqCst) {
            return;
        }
        let mut sequential_writer = self.sequential_writer.lock();
        let converter = self
            .shared
            .uploader
            .upload_referenced_local_files(&event.referenced_local_files());
        if sequential_writer.is_none() && !self.shared.uploader.may_be_slow() && converter.is_done()
        {
            if self.shared.writer.lock().out.is_none() {
                return;
            }
            Self::write_event(&self.shared, event.as_ref(), converter.get());
            return;
        }
        let sequential_writer =
            sequential_writer.get_or_insert_with(|| Self::start_sequential_writer(&self.shared));
        // The writer may already have ended; then the event is dropped.
        let _ = sequential_writer
            .pending_writes
            .send(Some((event.clone(), converter)));
    }

    // Java: com/google/devtools/build/lib/buildeventstream/transports/FileTransport.java:274 FileTransport.close
    // Java: com/google/devtools/build/lib/buildeventstream/transports/FileTransport.java:225 SequentialWriter.close
    fn close(&self) -> CloseFuture {
        let already_closed = self.is_closed.swap(true, Ordering::SeqCst);
        let sequential_writer = self.sequential_writer.lock();
        match sequential_writer.as_ref() {
            Some(sequential_writer) => {
                let close_future = &sequential_writer.close_future;
                if !already_closed && !close_future.is_done() {
                    // Close abruptly if the closing future is cancelled. Setting or cancelling
                    // the future drops the listener and what it holds.
                    // Java: com/google/devtools/build/lib/buildeventstream/transports/FileTransport.java:233 SequentialWriter.close
                    let shared = self.shared.clone();
                    let pending_writes = sequential_writer.pending_writes.clone();
                    let listener_future = close_future.clone();
                    close_future.add_cancel_listener(Box::new(move || {
                        Self::close_now(&shared, &pending_writes, &listener_future);
                    }));
                    // pendingWrites.put(CLOSE_EVENT_FUTURE); the writer thread completes the
                    // close future once the events before it are written.
                    let _ = sequential_writer.pending_writes.send(None);
                }
                close_future.clone()
            }
            None => {
                // PORT: without a writer thread (see the type's comment) the events are already
                // written; the stream is closed here and the future is complete.
                let mut close_future = self.close_future.lock();
                if close_future.is_none() {
                    Self::close_output(&self.shared);
                    *close_future = Some(CloseFuture::immediate(Self::close_result(&self.shared)));
                }
                close_future.clone().expect("set above")
            }
        }
    }

    // Java: com/google/devtools/build/lib/buildeventstream/transports/FileTransport.java:330 FileTransport.mayBeSlow
    fn may_be_slow(&self) -> bool {
        self.shared.uploader.may_be_slow()
    }

    // Java: com/google/devtools/build/lib/buildeventstream/transports/FileTransport.java:335 FileTransport.getBesUploadMode
    fn get_bes_upload_mode(&self) -> BesUploadMode {
        self.bes_upload_mode
    }

    // Java: com/google/devtools/build/lib/buildeventstream/transports/FileTransport.java:340 FileTransport.getUploader
    fn get_uploader(&self) -> Option<Arc<dyn BuildEventArtifactUploader>> {
        Some(self.shared.uploader.clone())
    }
}

/// Serializes events as `JsonFormat` lines.
// Java: com/google/devtools/build/lib/buildeventstream/transports/JsonFormatFileTransport.java:38 JsonFormatFileTransport
pub struct JsonFormatSerializer {
    json_printer: Printer,
}

/// A simple transport that writes the JSON representation of the protocol-buffer representation
/// of the events to a file.
pub type JsonFormatFileTransport = FileTransport<JsonFormatSerializer>;

/// `UNKNOWN_ANY_TYPE_ERROR_EVENT`: Gson's rendering of `UnknownAnyProtoError`.
// Java: com/google/devtools/build/lib/buildeventstream/transports/JsonFormatFileTransport.java:41 JsonFormatFileTransport.UNKNOWN_ANY_TYPE_ERROR_EVENT
pub const UNKNOWN_ANY_TYPE_ERROR_EVENT: &str =
    "{\"id\":\"unknown\",\"exception\":\"InvalidProtocolBufferException\"}";

impl JsonFormatFileTransport {
    // Java: com/google/devtools/build/lib/buildeventstream/transports/JsonFormatFileTransport.java:46 JsonFormatFileTransport.<init>
    pub fn new(
        output_stream: Box<dyn Write + Send>,
        options: Arc<BuildEventProtocolOptions>,
        uploader: Arc<dyn BuildEventArtifactUploader>,
        namer: Arc<dyn ArtifactGroupNamer>,
        type_registry: TypeRegistry,
        bes_upload_mode: BesUploadMode,
    ) -> Self {
        let json_printer = JsonFormat::printer()
            .using_type_registry(type_registry)
            .omitting_insignificant_whitespace();
        FileTransport::create(
            output_stream,
            options,
            uploader,
            namer,
            bes_upload_mode,
            JsonFormatSerializer { json_printer },
            "JsonFormatFileTransport",
        )
    }

    /// The registry `BuildEventServiceModule` passes: `TypeRegistry.newBuilder().add(
    /// SpawnExec.getDescriptor()).build()`.
    // Java: com/google/devtools/build/lib/buildeventservice/BuildEventServiceModule.java:821 BuildEventServiceModule.makeJsonTypeRegistry
    pub fn bep_type_registry() -> TypeRegistry {
        TypeRegistry::new_builder().add::<SpawnExec>().build()
    }
}

impl SerializeEvent for JsonFormatSerializer {
    // Java: com/google/devtools/build/lib/buildeventstream/transports/JsonFormatFileTransport.java:64 JsonFormatFileTransport.serializeEvent
    fn serialize_event(&self, build_event: &bes::BuildEvent) -> Vec<u8> {
        let proto_json_representation = match self.json_printer.print(build_event) {
            Ok(s) => s,
            Err(e) => {
                // Java: com/google/devtools/build/lib/buildeventstream/transports/JsonFormatFileTransport.java:71 JsonFormatFileTransport.serializeEvent
                // The event's argument is its `toString()`, the text format of the proto.
                blaze_util::server_logger::warning(
                    "com.google.devtools.build.lib.buildeventstream.transports.JsonFormatFileTransport",
                    "serializeEvent",
                    &format!(
                        "Failed to serialize to JSON due to Any type resolution failure: {}",
                        blaze_protos::text_format::printer().print_to_string(build_event)
                    ),
                    Some(&format!(
                        "com.google.protobuf.InvalidProtocolBufferException: {}",
                        e.get_message()
                    )),
                );
                UNKNOWN_ANY_TYPE_ERROR_EVENT.to_string()
            }
        };
        // getBytes(UTF_8) of the printed string: proto strings that hold internal strings come
        // out double encoded, as in Bazel.
        format!("{proto_json_representation}\n").into_bytes()
    }
}

/// Serializes events as length-delimited binary protos.
// Java: com/google/devtools/build/lib/buildeventstream/transports/BinaryFormatFileTransport.java:33 BinaryFormatFileTransport
pub struct BinaryFormatSerializer;

/// A simple transport that writes a varint delimited binary representation of
/// `BuildEvent` protocol buffers to a file.
pub type BinaryFormatFileTransport = FileTransport<BinaryFormatSerializer>;

impl BinaryFormatFileTransport {
    // Java: com/google/devtools/build/lib/buildeventstream/transports/BinaryFormatFileTransport.java:34 BinaryFormatFileTransport.<init>
    pub fn new(
        output_stream: Box<dyn Write + Send>,
        options: Arc<BuildEventProtocolOptions>,
        uploader: Arc<dyn BuildEventArtifactUploader>,
        namer: Arc<dyn ArtifactGroupNamer>,
        bes_upload_mode: BesUploadMode,
    ) -> Self {
        FileTransport::create(
            output_stream,
            options,
            uploader,
            namer,
            bes_upload_mode,
            BinaryFormatSerializer,
            "BinaryFormatFileTransport",
        )
    }
}

impl SerializeEvent for BinaryFormatSerializer {
    // Java: com/google/devtools/build/lib/buildeventstream/transports/BinaryFormatFileTransport.java:49 BinaryFormatFileTransport.serializeEvent
    fn serialize_event(&self, build_event: &bes::BuildEvent) -> Vec<u8> {
        let mut out = Vec::new();
        build_event.write_delimited_to(&mut out);
        out
    }
}

/// Serializes events as `TextFormat` blocks.
// Java: com/google/devtools/build/lib/buildeventstream/transports/TextFormatFileTransport.java:33 TextFormatFileTransport
pub struct TextFormatSerializer;

/// A simple transport that writes the text representation of the protocol-buffer
/// representation of the events to a file.
///
/// This class is used for debugging.
pub type TextFormatFileTransport = FileTransport<TextFormatSerializer>;

impl TextFormatFileTransport {
    // Java: com/google/devtools/build/lib/buildeventstream/transports/TextFormatFileTransport.java:34 TextFormatFileTransport.<init>
    pub fn new(
        output_stream: Box<dyn Write + Send>,
        options: Arc<BuildEventProtocolOptions>,
        uploader: Arc<dyn BuildEventArtifactUploader>,
        namer: Arc<dyn ArtifactGroupNamer>,
        bes_upload_mode: BesUploadMode,
    ) -> Self {
        FileTransport::create(
            output_stream,
            options,
            uploader,
            namer,
            bes_upload_mode,
            TextFormatSerializer,
            "TextFormatFileTransport",
        )
    }
}

impl SerializeEvent for TextFormatSerializer {
    // Java: com/google/devtools/build/lib/buildeventstream/transports/TextFormatFileTransport.java:49 TextFormatFileTransport.serializeEvent
    fn serialize_event(&self, build_event: &bes::BuildEvent) -> Vec<u8> {
        let proto_text_representation =
            blaze_protos::text_format::printer().print_to_string(build_event);
        // getBytes(UTF_8); the printer escapes every non-ASCII byte, so the text is ASCII.
        format!("event {{\n{proto_text_representation}}}\n\n").into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A write that fails with an OS error ends the transport with the oracle's line
    /// (`--build_event_binary_file=/dev/full`: ENOSPC; ~/.cache/blaze/work/server-5
    /// bw-order-oracle.txt, "ERROR: Unable to write all BEP events to file due to 'No space left on
    /// device'"). Blaze-only.
    #[test]
    fn exit_failure_on_a_full_device_prints_the_strerror_text() {
        let mut state = WriterState {
            out: None,
            failure: None,
        };
        FileTransport::<BinaryFormatSerializer>::exit_failure(
            &mut state,
            &std::io::Error::from_raw_os_error(28),
        );
        let failure = state.failure.expect("a failure");
        assert_eq!(
            failure.message,
            "Unable to write all BEP events to file due to 'No space left on device'"
        );
        assert_eq!(failure.code, "BES_FILE_WRITE_IO_ERROR");
    }

    type Record = (
        blaze_util::server_logger::Level,
        String,
        String,
        String,
        Option<String>,
    );

    static RECORDS: std::sync::Mutex<Vec<Record>> = std::sync::Mutex::new(Vec::new());

    fn capture(
        level: blaze_util::server_logger::Level,
        class: &str,
        method: &str,
        message: &str,
        cause: Option<&str>,
    ) {
        RECORDS.lock().unwrap().push((
            level,
            class.to_owned(),
            method.to_owned(),
            message.to_owned(),
            cause.map(str::to_owned),
        ));
    }

    /// `exitFailure` logs its message at SEVERE with the exception as the cause
    /// (FileTransport.java:193 `logger.atSevere().withCause(e).log("%s", message)`).
    #[test]
    fn exit_failure_logs_the_message_with_the_exception_as_its_cause() {
        blaze_util::server_logger::set_sink(capture);
        let mut state = WriterState {
            out: None,
            failure: None,
        };
        FileTransport::<BinaryFormatSerializer>::exit_failure(
            &mut state,
            &std::io::Error::from_raw_os_error(28),
        );
        let records = RECORDS.lock().unwrap();
        assert!(
            records.contains(&(
                blaze_util::server_logger::Level::Severe,
                SEQUENTIAL_WRITER_CLASS.to_owned(),
                "exitFailure".to_owned(),
                "Unable to write all BEP events to file due to 'No space left on device'"
                    .to_owned(),
                Some("java.io.IOException: No space left on device".to_owned()),
            )),
            "{records:?}"
        );
    }
}
