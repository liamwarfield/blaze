//! Port of `lib/remote/RemoteDownloadIdleTimeoutInterceptor.java`: cancels remote downloads
//! (`ByteStream.Read`) after a configured period without response data.
//!
//! The interceptor wraps a call in an [`IdleTimeoutCall`]; the channel
//! (`crate::grpc::channel`, the server-streaming calls) drives it at each step of the call:
//! `start`, `sendMessage`, `halfClose`, the response's headers and messages, the close, and the
//! cancel of a call given up. Each step moves a monotonic deadline; one task waits on the
//! scheduler, and when it runs early it schedules one successor for the time left. When the
//! deadline passes the call is cancelled, and the close it then sees is reported as
//! DEADLINE_EXCEEDED.

use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use crate::grpc::channel::java_duration_to_string;
use crate::util::scheduled_executor::{NanoTime, ScheduledExecutorService, ScheduledFuture};

/// `super.cancel(message, cause)`: cancels the wrapped call; `cause` is the status of the
/// `StatusRuntimeException` Java passes.
pub type CancelDelegate = Box<dyn Fn(&str, tonic::Status) + Send + Sync>;

/// The interceptor's configuration (`new RemoteDownloadIdleTimeoutInterceptor(timeout,
/// scheduler[, nanoTime])`).
// Java: com/google/devtools/build/lib/remote/RemoteDownloadIdleTimeoutInterceptor.java:38 RemoteDownloadIdleTimeoutInterceptor
#[derive(Clone)]
pub struct RemoteDownloadIdleTimeoutInterceptor {
    timeout_nanos: i64,
    scheduler: Arc<dyn ScheduledExecutorService>,
    nano_time: NanoTime,
}

impl RemoteDownloadIdleTimeoutInterceptor {
    // Java: com/google/devtools/build/lib/remote/RemoteDownloadIdleTimeoutInterceptor.java:43 RemoteDownloadIdleTimeoutInterceptor.<init>
    pub fn new(
        timeout: Duration,
        scheduler: Arc<dyn ScheduledExecutorService>,
    ) -> RemoteDownloadIdleTimeoutInterceptor {
        Self::with_nano_time(
            timeout,
            scheduler,
            crate::util::scheduled_executor::system_nano_time(),
        )
    }

    // Java: com/google/devtools/build/lib/remote/RemoteDownloadIdleTimeoutInterceptor.java:47 RemoteDownloadIdleTimeoutInterceptor.<init>
    pub fn with_nano_time(
        timeout: Duration,
        scheduler: Arc<dyn ScheduledExecutorService>,
        nano_time: NanoTime,
    ) -> RemoteDownloadIdleTimeoutInterceptor {
        RemoteDownloadIdleTimeoutInterceptor {
            timeout_nanos: timeout.as_nanos() as i64,
            scheduler,
            nano_time,
        }
    }

    /// `interceptCall(method, callOptions, next)` for a call to `method`: `None` (the call goes
    /// through unchanged) unless it is `ByteStream.Read`, else the call's [`IdleTimeoutCall`],
    /// which cancels the wrapped call through `cancel_delegate`.
    // Java: com/google/devtools/build/lib/remote/RemoteDownloadIdleTimeoutInterceptor.java:55 RemoteDownloadIdleTimeoutInterceptor.interceptCall
    pub fn intercept_call(
        &self,
        method: &crate::grpc::channel::Method,
        cancel_delegate: CancelDelegate,
    ) -> Option<Arc<IdleTimeoutCall>> {
        if *method != crate::grpc::channel::methods::READ {
            return None;
        }
        Some(IdleTimeoutCall::new(
            method.full_method_name().to_string(),
            self.timeout_nanos,
            self.scheduler.clone(),
            self.nano_time.clone(),
            cancel_delegate,
        ))
    }
}

#[derive(Default)]
struct State {
    timeout_future: Option<Arc<dyn ScheduledFuture>>,
    deadline_nanos: i64,
    closed: bool,
    timed_out: bool,
}

/// A call with an idle timeout (`IdleTimeoutCall`). Each method takes the wrapped call's or the
/// listener's own action (`forward`), which runs whatever the timeout's bookkeeping does: a
/// scheduler that throws makes the method return its error after the action ran (Java's
/// `try { resetTimeout(); } finally { super.<method>(...); }`).
// Java: com/google/devtools/build/lib/remote/RemoteDownloadIdleTimeoutInterceptor.java:66 RemoteDownloadIdleTimeoutInterceptor.IdleTimeoutCall
pub struct IdleTimeoutCall {
    method_name: String,
    timeout_nanos: i64,
    scheduler: Arc<dyn ScheduledExecutorService>,
    nano_time: NanoTime,
    cancel_delegate: CancelDelegate,
    this: Weak<IdleTimeoutCall>,
    state: Mutex<State>,
}

impl IdleTimeoutCall {
    // Java: com/google/devtools/build/lib/remote/RemoteDownloadIdleTimeoutInterceptor.java:80 RemoteDownloadIdleTimeoutInterceptor.IdleTimeoutCall.<init>
    fn new(
        method_name: String,
        timeout_nanos: i64,
        scheduler: Arc<dyn ScheduledExecutorService>,
        nano_time: NanoTime,
        cancel_delegate: CancelDelegate,
    ) -> Arc<IdleTimeoutCall> {
        Arc::new_cyclic(|this| IdleTimeoutCall {
            method_name,
            timeout_nanos,
            scheduler,
            nano_time,
            cancel_delegate,
            this: this.clone(),
            state: Mutex::new(State::default()),
        })
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `start(listener, headers)`: `super.start(...)` (`forward`), then the first reset.
    // Java: com/google/devtools/build/lib/remote/RemoteDownloadIdleTimeoutInterceptor.java:93 RemoteDownloadIdleTimeoutInterceptor.IdleTimeoutCall.start
    pub fn start(&self, forward: impl FnOnce()) -> Result<(), String> {
        forward();
        self.reset_timeout()
    }

    /// The listener's `onHeaders(headers)`.
    // Java: com/google/devtools/build/lib/remote/RemoteDownloadIdleTimeoutInterceptor.java:97 RemoteDownloadIdleTimeoutInterceptor.IdleTimeoutCall.start
    pub fn on_headers(&self, forward: impl FnOnce()) -> Result<(), String> {
        let result = self.reset_timeout();
        forward();
        result
    }

    /// The listener's `onMessage(message)`.
    // Java: com/google/devtools/build/lib/remote/RemoteDownloadIdleTimeoutInterceptor.java:106 RemoteDownloadIdleTimeoutInterceptor.IdleTimeoutCall.start
    pub fn on_message(&self, forward: impl FnOnce()) -> Result<(), String> {
        let result = self.reset_timeout();
        forward();
        result
    }

    /// The listener's `onClose(status, trailers)`: the status the listener is given. A call
    /// this timeout cancelled closes with CANCELLED, which is reported as DEADLINE_EXCEEDED
    /// (with the timeout's message), so that retry classification sees a deadline.
    // Java: com/google/devtools/build/lib/remote/RemoteDownloadIdleTimeoutInterceptor.java:115 RemoteDownloadIdleTimeoutInterceptor.IdleTimeoutCall.start
    pub fn on_close(&self, status: tonic::Status) -> tonic::Status {
        let status_to_forward = {
            let state = self.state();
            if state.timed_out && status.code() == tonic::Code::Cancelled {
                tonic::Status::deadline_exceeded(self.timeout_message())
            } else {
                status
            }
        };
        self.close_timeout();
        status_to_forward
    }

    // Java: com/google/devtools/build/lib/remote/RemoteDownloadIdleTimeoutInterceptor.java:137 RemoteDownloadIdleTimeoutInterceptor.IdleTimeoutCall.sendMessage
    pub fn send_message(&self, forward: impl FnOnce()) -> Result<(), String> {
        let result = self.reset_timeout();
        forward();
        result
    }

    // Java: com/google/devtools/build/lib/remote/RemoteDownloadIdleTimeoutInterceptor.java:146 RemoteDownloadIdleTimeoutInterceptor.IdleTimeoutCall.halfClose
    pub fn half_close(&self, forward: impl FnOnce()) -> Result<(), String> {
        let result = self.reset_timeout();
        forward();
        result
    }

    /// `cancel(message, cause)` of the call by its caller.
    // Java: com/google/devtools/build/lib/remote/RemoteDownloadIdleTimeoutInterceptor.java:155 RemoteDownloadIdleTimeoutInterceptor.IdleTimeoutCall.cancel
    pub fn cancel(&self, forward: impl FnOnce()) {
        self.close_timeout();
        forward();
    }

    // Java: com/google/devtools/build/lib/remote/RemoteDownloadIdleTimeoutInterceptor.java:164 RemoteDownloadIdleTimeoutInterceptor.IdleTimeoutCall.resetTimeout
    fn reset_timeout(&self) -> Result<(), String> {
        let mut state = self.state();
        if state.closed || state.timed_out {
            return Ok(());
        }
        state.deadline_nanos = (self.nano_time)() + self.timeout_nanos;
        if state.timeout_future.is_none() {
            state.timeout_future = Some(self.schedule_on_timeout(self.timeout_nanos)?);
        }
        Ok(())
    }

    fn schedule_on_timeout(&self, delay_nanos: i64) -> Result<Arc<dyn ScheduledFuture>, String> {
        let this = self.this.clone();
        self.scheduler.schedule(
            Box::new(move || {
                if let Some(this) = this.upgrade() {
                    this.on_timeout();
                }
            }),
            delay_nanos,
        )
    }

    // Java: com/google/devtools/build/lib/remote/RemoteDownloadIdleTimeoutInterceptor.java:176 RemoteDownloadIdleTimeoutInterceptor.IdleTimeoutCall.closeTimeout
    fn close_timeout(&self) {
        let mut state = self.state();
        state.closed = true;
        if let Some(timeout_future) = state.timeout_future.take() {
            timeout_future.cancel(false);
        }
    }

    /// The scheduled task: when the deadline has moved, one successor for the time left; else
    /// the call is cancelled with DEADLINE_EXCEEDED.
    // Java: com/google/devtools/build/lib/remote/RemoteDownloadIdleTimeoutInterceptor.java:186 RemoteDownloadIdleTimeoutInterceptor.IdleTimeoutCall.onTimeout
    pub fn on_timeout(&self) {
        {
            let mut state = self.state();
            if state.closed || state.timed_out {
                return;
            }
            let remaining_nanos = state.deadline_nanos - (self.nano_time)();
            if remaining_nanos > 0 {
                state.timeout_future = None;
                // PORT: an exception of the scheduler here goes to Java's scheduler thread,
                // which drops it; the timeout is then not rescheduled.
                state.timeout_future = self.schedule_on_timeout(remaining_nanos).ok();
                return;
            }
            state.timed_out = true;
            state.timeout_future = None;
        }
        let message = self.timeout_message();
        (self.cancel_delegate)(&message, tonic::Status::deadline_exceeded(message.clone()));
    }

    // Java: com/google/devtools/build/lib/remote/RemoteDownloadIdleTimeoutInterceptor.java:205 RemoteDownloadIdleTimeoutInterceptor.IdleTimeoutCall.timeoutMessage
    fn timeout_message(&self) -> String {
        format!(
            "Remote download idle timeout exceeded after {} for {}",
            java_duration_to_string(Duration::from_nanos(self.timeout_nanos.max(0) as u64)),
            self.method_name
        )
    }
}
