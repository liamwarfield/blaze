//! Port of `StarlarkDebugServer`: the debug server, its client listener thread and the request
//! handlers.

use std::io;
use std::net::TcpListener;
use std::sync::Arc;

use blaze_events::{Event, EventHandler};
use blaze_protos::starlark_debugging::{
    ContinueExecutionRequest, DebugEvent, DebugRequest, EvaluateRequest, GetChildrenRequest,
    ListFramesRequest, PauseThreadRequest, SetBreakpointsRequest, Stepping as SteppingProto,
    debug_request::Payload,
};
use blaze_starlark::debug::{DebugLocation, Debugger};
use starlark::eval::Evaluator;

use crate::event_helper;
use crate::thread_handler::{DebugRequestException, ResumeError, ThreadHandler};
use crate::transport::DebugServerTransport;

/// Callbacks at the debugging lifecycle's steps.
// Java: com/google/devtools/build/lib/starlarkdebug/server/StarlarkDebugServer.java:262 StarlarkDebugServer.DebugCallback
pub trait DebugCallback: Send + Sync {
    /// Called with the paths that have breakpoints when the client starts debugging.
    // Java: com/google/devtools/build/lib/starlarkdebug/server/StarlarkDebugServer.java:268 StarlarkDebugServer.DebugCallback.beforeDebuggingStart
    fn before_debugging_start(&self, _break_point_paths: &[String]) {}

    /// Blocks until debugging may start, if the callback requires it.
    // Java: com/google/devtools/build/lib/starlarkdebug/server/StarlarkDebugServer.java:270 StarlarkDebugServer.DebugCallback.maybeBlockBeforeStart
    fn maybe_block_before_start(&self) {}

    // Java: com/google/devtools/build/lib/starlarkdebug/server/StarlarkDebugServer.java:272 StarlarkDebugServer.DebugCallback.onClose
    fn on_close(&self) {}
}

/// `DebugCallback.noop()`.
// Java: com/google/devtools/build/lib/starlarkdebug/server/StarlarkDebugServer.java:264 StarlarkDebugServer.DebugCallback.noop
pub struct NoopCallback;

impl DebugCallback for NoopCallback {}

/// Manages the network socket and debugging state for threads running Starlark code.
// Java: com/google/devtools/build/lib/starlarkdebug/server/StarlarkDebugServer.java:32 StarlarkDebugServer
pub struct StarlarkDebugServer {
    event_handler: Arc<dyn EventHandler>,
    callback: Arc<dyn DebugCallback>,
    thread_handler: ThreadHandler,
    transport: DebugServerTransport,
    verbose_logging: bool,
}

impl StarlarkDebugServer {
    /// Initializes debugging support, setting up any debugging-specific overrides, then opens
    /// the debug server socket and blocks waiting for an incoming connection.
    // Java: com/google/devtools/build/lib/starlarkdebug/server/StarlarkDebugServer.java:42 StarlarkDebugServer.createAndWaitForConnection
    pub fn create_and_wait_for_connection(
        event_handler: Arc<dyn EventHandler>,
        port: u16,
        verbose_logging: bool,
        callback: Arc<dyn DebugCallback>,
    ) -> io::Result<Arc<StarlarkDebugServer>> {
        // new ServerSocket(port): the wildcard address (IPv6 and IPv4 where the JVM prefers the
        // dual stack, else IPv4 only).
        let server_socket =
            TcpListener::bind(("::", port)).or_else(|_| TcpListener::bind(("0.0.0.0", port)))?;
        Self::create_and_wait_for_connection_on(
            event_handler,
            server_socket,
            verbose_logging,
            callback,
        )
    }

    // Java: com/google/devtools/build/lib/starlarkdebug/server/StarlarkDebugServer.java:57 StarlarkDebugServer.createAndWaitForConnection
    pub fn create_and_wait_for_connection_on(
        event_handler: Arc<dyn EventHandler>,
        server_socket: TcpListener,
        verbose_logging: bool,
        callback: Arc<dyn DebugCallback>,
    ) -> io::Result<Arc<StarlarkDebugServer>> {
        let transport = DebugServerTransport::create_and_wait_for_client(
            event_handler.clone(),
            server_socket,
            verbose_logging,
        )?;
        let server = Arc::new(StarlarkDebugServer {
            event_handler,
            callback,
            thread_handler: ThreadHandler::default(),
            transport,
            verbose_logging,
        });
        Self::listen_for_client_requests(server.clone());
        Ok(server)
    }

    /// Starts a worker thread listening for and responding to client debug requests.
    // Java: com/google/devtools/build/lib/starlarkdebug/server/StarlarkDebugServer.java:95 StarlarkDebugServer.listenForClientRequests
    fn listen_for_client_requests(server: Arc<StarlarkDebugServer>) {
        std::thread::Builder::new()
            .name("starlark-debug-server".to_owned())
            .spawn(move || {
                loop {
                    let Some(request) = server.transport.read_client_request() else {
                        break;
                    };
                    match server.handle_client_request(&request) {
                        Ok(Some(response)) => server.transport.post_event(&response),
                        Ok(None) => {}
                        Err(thrown) => {
                            // catch (Throwable e)
                            if !server.transport.is_closed() {
                                server.event_handler.handle(&Event::error(format!(
                                    "Debug server listener thread died: {thrown}"
                                )));
                            }
                            break;
                        }
                    }
                }
                server.event_handler.handle(&Event::info(
                    "Debug server listener thread closed; shutting down debug server and \
                     resuming all threads",
                ));
                server.close_server();
            })
            .expect("OutOfMemoryError: unable to create native thread");
    }

    // Java: com/google/devtools/build/lib/starlarkdebug/server/StarlarkDebugServer.java:131 StarlarkDebugServer.close
    fn close_server(&self) {
        if self.verbose_logging {
            self.event_handler
                .handle(&Event::debug("Closing debug server"));
        }
        match self.transport.close() {
            Ok(()) => self.callback.on_close(),
            // Java appends `Throwables.getStackTraceAsString(e)`: its first line, the exception's
            // `toString()`, and not the Java frames that follow (declared deviation, ruling of
            // 2026-12-02).
            Err(e) => self.event_handler.handle(&Event::error(format!(
                "Error shutting down the debug server: {}",
                java_io_exception_line(&e)
            ))),
        }
        // ensure no threads are left paused, otherwise the build command will never complete
        self.thread_handler.resume_all_threads();
    }

    /// Handles a request from the client, and returns the response, where relevant.
    // Java: com/google/devtools/build/lib/starlarkdebug/server/StarlarkDebugServer.java:164 StarlarkDebugServer.handleClientRequest
    ///
    /// `Err` is a Java exception other than `DebugRequestException` (its `Throwable.toString()`),
    /// which ends the client listener.
    pub fn handle_client_request(
        &self,
        request: &DebugRequest,
    ) -> Result<Option<DebugEvent>, String> {
        let sequence_number = request.sequence_number;
        let result = match &request.payload {
            Some(Payload::StartDebugging(_)) => {
                self.callback
                    .before_debugging_start(&self.thread_handler.get_breakpoint_file_paths());
                self.thread_handler.resume_all_threads();
                Ok(event_helper::start_debugging_response(sequence_number))
            }
            Some(Payload::ListFrames(r)) => {
                self.list_frames(sequence_number, r).map_err(Into::into)
            }
            Some(Payload::SetBreakpoints(r)) => Ok(self.set_breakpoints(sequence_number, r)),
            Some(Payload::ContinueExecution(r)) => self.continue_execution(sequence_number, r),
            Some(Payload::PauseThread(r)) => {
                self.pause_thread(sequence_number, r).map_err(Into::into)
            }
            Some(Payload::Evaluate(r)) => self.evaluate(sequence_number, r).map_err(Into::into),
            Some(Payload::GetChildren(r)) => {
                self.get_children(sequence_number, r).map_err(Into::into)
            }
            None => {
                // DebugEventHelper.error(sequenceNumber, "No request payload found") is built
                // and dropped; the unhandled-type error follows.
                Ok(event_helper::error_with(
                    sequence_number,
                    "Unhandled request type: PAYLOAD_NOT_SET",
                ))
            }
        };
        match result {
            Ok(event) => Ok(Some(event)),
            Err(ResumeError::Request(e)) => {
                Ok(Some(event_helper::error_with(sequence_number, &e.0)))
            }
            // Java's listener prints `Throwables.getStackTraceAsString(e)`: its first line,
            // `Throwable.toString()`, is ported; the Java frames that follow are left out (declared
            // deviation, ruling of 2026-12-02).
            Err(ResumeError::UnsupportedStepping) => {
                Err("java.lang.IllegalArgumentException: Unsupported stepping type".to_owned())
            }
        }
    }

    // Java: com/google/devtools/build/lib/starlarkdebug/server/StarlarkDebugServer.java:196 StarlarkDebugServer.listFrames
    fn list_frames(
        &self,
        sequence_number: i64,
        request: &ListFramesRequest,
    ) -> Result<DebugEvent, DebugRequestException> {
        let frames = self.thread_handler.list_frames(request.thread_id)?;
        Ok(event_helper::list_frames_response(sequence_number, frames))
    }

    // Java: com/google/devtools/build/lib/starlarkdebug/server/StarlarkDebugServer.java:204 StarlarkDebugServer.setBreakpoints
    fn set_breakpoints(&self, sequence_number: i64, request: &SetBreakpointsRequest) -> DebugEvent {
        self.thread_handler.set_breakpoints(&request.breakpoint);
        event_helper::set_breakpoints_response(sequence_number)
    }

    // Java: com/google/devtools/build/lib/starlarkdebug/server/StarlarkDebugServer.java:211 StarlarkDebugServer.evaluate
    fn evaluate(
        &self,
        sequence_number: i64,
        request: &EvaluateRequest,
    ) -> Result<DebugEvent, DebugRequestException> {
        let value = self
            .thread_handler
            .evaluate(request.thread_id, &request.statement)?;
        Ok(event_helper::evaluate_response(sequence_number, value))
    }

    // Java: com/google/devtools/build/lib/starlarkdebug/server/StarlarkDebugServer.java:219 StarlarkDebugServer.getChildren
    fn get_children(
        &self,
        sequence_number: i64,
        request: &GetChildrenRequest,
    ) -> Result<DebugEvent, DebugRequestException> {
        let children = self
            .thread_handler
            .get_children_for_value(request.thread_id, request.value_id)?;
        Ok(event_helper::get_children_response(
            sequence_number,
            children,
        ))
    }

    // Java: com/google/devtools/build/lib/starlarkdebug/server/StarlarkDebugServer.java:228 StarlarkDebugServer.continueExecution
    fn continue_execution(
        &self,
        sequence_number: i64,
        request: &ContinueExecutionRequest,
    ) -> Result<DebugEvent, ResumeError> {
        let thread_id = request.thread_id;
        if thread_id == 0 {
            self.thread_handler.resume_all_threads();
            return Ok(event_helper::continue_execution_response(sequence_number));
        }
        // An enum value the proto does not know is `UNRECOGNIZED`.
        let stepping = SteppingProto::try_from(request.stepping).ok();
        self.thread_handler.resume_thread(thread_id, stepping)?;
        Ok(event_helper::continue_execution_response(sequence_number))
    }

    // Java: com/google/devtools/build/lib/starlarkdebug/server/StarlarkDebugServer.java:240 StarlarkDebugServer.pauseThread
    fn pause_thread(
        &self,
        sequence_number: i64,
        request: &PauseThreadRequest,
    ) -> Result<DebugEvent, DebugRequestException> {
        let thread_id = request.thread_id;
        if thread_id == 0 {
            self.thread_handler.pause_all_threads();
        } else {
            self.thread_handler.pause_thread(thread_id)?;
        }
        Ok(event_helper::pause_thread_response(sequence_number))
    }
}

/// `Throwable.toString()` of the `IOException` Java's `Socket.close()` throws for `e`: the class
/// and the operating system's message (Rust's ` (os error N)` suffix left out).
fn java_io_exception_line(e: &io::Error) -> String {
    let text = e.to_string();
    let message = match text.rfind(" (os error ") {
        Some(i) if text.ends_with(')') => &text[..i],
        _ => &text,
    };
    format!("java.io.IOException: {message}")
}

impl Debugger for StarlarkDebugServer {
    // Java: com/google/devtools/build/lib/starlarkdebug/server/StarlarkDebugServer.java:156 StarlarkDebugServer.before
    fn before(&self, eval: &mut Evaluator<'_, '_, '_>, location: &DebugLocation) {
        if !self.transport.is_closed() {
            self.thread_handler
                .pause_if_necessary(eval, location, &self.transport);
        }
    }

    // Java: com/google/devtools/build/lib/starlarkdebug/server/StarlarkDebugServer.java:131 StarlarkDebugServer.close
    fn close(&self) {
        self.close_server();
    }
}

#[cfg(test)]
mod tests {
    use super::java_io_exception_line;
    use std::io;

    #[test]
    fn io_exception_line_is_class_and_os_message() {
        assert_eq!(
            java_io_exception_line(&io::Error::from_raw_os_error(9)),
            "java.io.IOException: Bad file descriptor"
        );
        assert_eq!(
            java_io_exception_line(&io::Error::other("closed")),
            "java.io.IOException: closed"
        );
    }
}
