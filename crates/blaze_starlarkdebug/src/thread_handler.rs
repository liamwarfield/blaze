//! Port of `ThreadHandler`: the paused and stepping threads of the debug server, its
//! breakpoints, and what a paused thread answers.
//!
//! PORT: Java's client thread reads a paused `StarlarkThread` directly (its call stack, its
//! module, `Starlark.execFile` on it) while the thread waits on a semaphore. A starlark-rust
//! `Evaluator` is borrowed by the thread that runs it, so here the paused thread waits on a
//! channel and answers the client's requests itself (list frames, evaluate, get children); the
//! client thread sends a request and waits for the answer. Requests are handled one at a time
//! in both, so the order of events and responses is Java's.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc;

use blaze_protos::starlark_debugging::{
    Breakpoint, Error as ErrorProto, Frame, PauseReason, PausedThread, Stepping as SteppingProto,
    Value as ValueProto, breakpoint::Condition,
};
use blaze_starlark::debug::{self, DebugFrameKind, DebugLocation, ReadyToPause};
use blaze_starlark::file_kind::FileKind;
use parking_lot::{Mutex, RwLock};
use starlark::eval::Evaluator;
use starlark::syntax::AstModule;
use starlark::values::{FrozenValue, Value, ValueLike};

use crate::event_helper;
use crate::serialization::{DebugObject, ThreadObjectMap, get_children, get_value_proto};
use crate::transport::DebugServerTransport;

/// An error answering a client request (its message goes back in an `Error` event).
// Java: com/google/devtools/build/lib/starlarkdebug/server/DebugRequestException.java:21 DebugRequestException
#[derive(Debug, Clone)]
pub struct DebugRequestException(pub String);

/// What a resume request can fail with: a request error, or Java's
/// `IllegalArgumentException("Unsupported stepping type")` of an unknown stepping value, which
/// is no `DebugRequestException` and ends the client listener (`StarlarkDebugServer`).
#[derive(Debug, Clone)]
pub enum ResumeError {
    Request(DebugRequestException),
    // Java: com/google/devtools/build/lib/starlarkdebug/server/DebugEventHelper.java:185 DebugEventHelper.convertSteppingEnum
    UnsupportedStepping,
}

impl From<DebugRequestException> for ResumeError {
    fn from(e: DebugRequestException) -> ResumeError {
        ResumeError::Request(e)
    }
}

/// What the client asks of a paused thread.
enum Command {
    ListFrames(mpsc::Sender<Vec<Frame>>),
    Evaluate(
        String,
        mpsc::Sender<Result<ValueProto, DebugRequestException>>,
    ),
    GetChildren(
        i64,
        mpsc::Sender<Result<Vec<ValueProto>, DebugRequestException>>,
    ),
    Resume,
}

/// Information about a paused thread.
// Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadHandler.java:50 ThreadHandler.PausedThreadState
struct PausedThreadState {
    /// Java `thread.getCallStackSize()` at the pause, for `Debug.stepControl`.
    depth: usize,
    commands: mpsc::Sender<Command>,
}

/// The debugger's global state.
// Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadHandler.java:86 ThreadHandler.DebuggerState
#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq)]
enum DebuggerState {
    /// no StartDebuggingRequest has yet been received; all threads are paused
    Initializing = 0,
    /// all threads are paused in response to a PauseThreadRequest with id=0
    AllThreadsPaused = 1,
    /// normal running: threads are not globally paused
    Running = 2,
}

/// A breakpoint's location: path and line (all breakpoints cover the entire line).
type BreakpointKey = (String, u32);

#[derive(Default)]
struct Threads {
    // Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadHandler.java:97 ThreadHandler.pausedThreads
    paused_threads: HashMap<i64, PausedThreadState>,
    // Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadHandler.java:101 ThreadHandler.steppingThreads
    stepping_threads: HashMap<i64, ReadyToPause>,
    /// Threads taken out of `paused_threads` without being released: Java's
    /// `resumePausedThread` removes the thread before `Debug.stepControl` throws for an unknown
    /// stepping value, and its semaphore is never released (the thread stays blocked). Keeping
    /// the channel keeps the thread waiting.
    unreleased: Vec<mpsc::Sender<Command>>,
}

/// Handles all thread-related operations of the debug server.
// Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadHandler.java:47 ThreadHandler
pub struct ThreadHandler {
    debugger_state: AtomicU8,
    threads: Mutex<Threads>,
    // Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadHandler.java:106 ThreadHandler.breakpoints
    breakpoints: RwLock<Arc<HashMap<BreakpointKey, Breakpoint>>>,
    // Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadHandler.java:121 ThreadHandler.threadsToPause
    threads_to_pause: Mutex<HashSet<i64>>,
}

thread_local! {
    /// Threads which are currently servicing a client request: no pausing inside an evaluation.
    // Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadHandler.java:112 ThreadHandler.servicingEvalRequest
    static SERVICING_EVAL_REQUEST: Cell<bool> = const { Cell::new(false) };
}

/// `Thread.currentThread().getId()`: the same number the profiler records for the thread
/// (one id per Java thread, which an evaluation helper thread shares with its caller).
// Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadHandler.java:230 ThreadHandler.pauseIfNecessary
// Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadHandler.java:333 ThreadHandler.pauseCurrentThread
// Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadHandler.java:350 ThreadHandler.shouldPauseCurrentThread
pub fn current_thread_id() -> i64 {
    blaze_util::profiler::thread_metadata::current_thread_id()
}

/// `Thread.currentThread().getName()`.
// Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadHandler.java:336 ThreadHandler.pauseCurrentThread
fn current_thread_name() -> String {
    blaze_util::profiler::thread_metadata::current_thread_name()
}

impl Default for ThreadHandler {
    fn default() -> Self {
        ThreadHandler {
            debugger_state: AtomicU8::new(DebuggerState::Initializing as u8),
            threads: Mutex::new(Threads::default()),
            breakpoints: RwLock::new(Arc::new(HashMap::new())),
            threads_to_pause: Mutex::new(HashSet::new()),
        }
    }
}

impl ThreadHandler {
    fn state(&self) -> DebuggerState {
        match self.debugger_state.load(Ordering::SeqCst) {
            0 => DebuggerState::Initializing,
            1 => DebuggerState::AllThreadsPaused,
            _ => DebuggerState::Running,
        }
    }

    fn set_state(&self, state: DebuggerState) {
        self.debugger_state.store(state as u8, Ordering::SeqCst);
    }

    // Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadHandler.java:124 ThreadHandler.pauseAllThreads
    pub fn pause_all_threads(&self) {
        self.set_state(DebuggerState::AllThreadsPaused);
    }

    // Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadHandler.java:129 ThreadHandler.pauseThread
    pub fn pause_thread(&self, thread_id: i64) -> Result<(), DebugRequestException> {
        let threads = self.threads.lock();
        if !threads.stepping_threads.contains_key(&thread_id) {
            let error = if threads.paused_threads.contains_key(&thread_id) {
                "Thread is already paused"
            } else {
                "Unknown thread: only threads which are currently stepping can be paused"
            };
            return Err(DebugRequestException(error.to_owned()));
        }
        self.threads_to_pause.lock().insert(thread_id);
        Ok(())
    }

    // Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadHandler.java:142 ThreadHandler.setBreakpoints
    pub fn set_breakpoints(&self, breakpoints: &[Breakpoint]) {
        let mut map = HashMap::new();
        for breakpoint in breakpoints {
            let Some(Condition::Location(location)) = &breakpoint.condition else {
                continue;
            };
            // all breakpoints cover the entire line, so unset the column number
            map.insert(
                (location.path.clone(), location.line_number),
                breakpoint.clone(),
            );
        }
        *self.breakpoints.write() = Arc::new(map);
    }

    /// Returns a set of paths of all the files that currently have breakpoints.
    // Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadHandler.java:157 ThreadHandler.getBreakpointFilePaths
    pub fn get_breakpoint_file_paths(&self) -> Vec<String> {
        let mut paths: Vec<String> = Vec::new();
        for (path, _) in self.breakpoints.read().keys() {
            if !paths.contains(path) {
                paths.push(path.clone());
            }
        }
        paths
    }

    /// Resumes all threads. Any currently stepping threads have their stepping behavior cleared,
    /// so will run unconditionally.
    // Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadHandler.java:167 ThreadHandler.resumeAllThreads
    pub fn resume_all_threads(&self) {
        self.threads_to_pause.lock().clear();
        self.set_state(DebuggerState::Running);
        let mut threads = self.threads.lock();
        let ids: Vec<i64> = threads.paused_threads.keys().copied().collect();
        for id in ids {
            // continue-all doesn't support stepping.
            let _ = Self::resume_paused_thread(&mut threads, id, Some(SteppingProto::None));
        }
        threads.stepping_threads.clear();
    }

    /// Unpauses the given thread if it is currently paused. Also unsets {@link
    /// #pauseAllThreads}.
    // Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadHandler.java:184 ThreadHandler.resumeThread
    ///
    /// `stepping` is `None` for a value the proto enum does not know (Java `UNRECOGNIZED`).
    pub fn resume_thread(
        &self,
        thread_id: i64,
        stepping: Option<SteppingProto>,
    ) -> Result<(), ResumeError> {
        // once the user has requested any thread be resumed, don't continue pausing future threads
        self.set_state(DebuggerState::Running);
        let mut threads = self.threads.lock();
        self.threads_to_pause.lock().remove(&thread_id);
        if threads.stepping_threads.remove(&thread_id).is_some() {
            return Ok(());
        }
        if !threads.paused_threads.contains_key(&thread_id) {
            return Err(DebugRequestException(format!(
                "Unknown thread {thread_id}: cannot resume."
            ))
            .into());
        }
        Self::resume_paused_thread(&mut threads, thread_id, stepping)
    }

    /// Unpauses a currently-paused thread.
    // Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadHandler.java:204 ThreadHandler.resumePausedThread
    fn resume_paused_thread(
        threads: &mut Threads,
        thread_id: i64,
        stepping: Option<SteppingProto>,
    ) -> Result<(), ResumeError> {
        let Some(thread) = threads.paused_threads.remove(&thread_id) else {
            return Ok(());
        };
        let Some(stepping) = stepping.map(event_helper::convert_stepping_enum) else {
            // convertSteppingEnum throws before the semaphore is released.
            threads.unreleased.push(thread.commands);
            return Err(ResumeError::UnsupportedStepping);
        };
        if let Some(ready_to_pause) = debug::step_control(thread.depth, stepping) {
            threads.stepping_threads.insert(thread_id, ready_to_pause);
        }
        let _ = thread.commands.send(Command::Resume);
        Ok(())
    }

    /// Handles a paused thread's frame, evaluation and children requests.
    fn ask_paused<T>(
        &self,
        thread_id: i64,
        make: impl FnOnce(mpsc::Sender<T>) -> Command,
    ) -> Result<T, DebugRequestException> {
        let (reply, answer) = mpsc::channel();
        {
            let threads = self.threads.lock();
            let Some(thread) = threads.paused_threads.get(&thread_id) else {
                return Err(DebugRequestException(format!(
                    "Thread {thread_id} is not paused or does not exist."
                )));
            };
            thread.commands.send(make(reply)).map_err(|_| {
                DebugRequestException(format!(
                    "Thread {thread_id} is not paused or does not exist."
                ))
            })?;
        }
        answer.recv().map_err(|_| {
            DebugRequestException(format!(
                "Thread {thread_id} is not paused or does not exist."
            ))
        })
    }

    /// Pauses the current thread if there's an unresolved pause request, or the thread hit a
    /// breakpoint or a stepping condition.
    // Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadHandler.java:215 ThreadHandler.pauseIfNecessary
    pub fn pause_if_necessary(
        &self,
        eval: &mut Evaluator<'_, '_, '_>,
        location: &DebugLocation,
        transport: &DebugServerTransport,
    ) {
        if SERVICING_EVAL_REQUEST.with(|s| s.get()) {
            return;
        }
        let (pause_reason, error) = match self.should_pause_current_thread(eval, location) {
            Ok(None) => return,
            Ok(Some(reason)) => (reason, None),
            Err(message) => (
                PauseReason::ConditionalBreakpointError,
                Some(ErrorProto { message }),
            ),
        };
        let thread_id = current_thread_id();
        self.threads_to_pause.lock().remove(&thread_id);
        self.threads.lock().stepping_threads.remove(&thread_id);
        self.pause_current_thread(eval, location, transport, pause_reason, error);
    }

    // Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadHandler.java:239 ThreadHandler.listFrames
    pub fn list_frames(&self, thread_id: i64) -> Result<Vec<Frame>, DebugRequestException> {
        self.ask_paused(thread_id, Command::ListFrames)
    }

    // Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadHandler.java:254 ThreadHandler.getChildrenForValue
    pub fn get_children_for_value(
        &self,
        thread_id: i64,
        value_id: i64,
    ) -> Result<Vec<ValueProto>, DebugRequestException> {
        self.ask_paused(thread_id, |reply| Command::GetChildren(value_id, reply))?
    }

    // Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadHandler.java:272 ThreadHandler.evaluate
    pub fn evaluate(
        &self,
        thread_id: i64,
        statement: &str,
    ) -> Result<ValueProto, DebugRequestException> {
        self.ask_paused(thread_id, |reply| {
            Command::Evaluate(statement.to_owned(), reply)
        })?
    }

    // Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadHandler.java:327 ThreadHandler.pauseCurrentThread
    fn pause_current_thread<'v>(
        &self,
        eval: &mut Evaluator<'v, '_, '_>,
        location: &DebugLocation,
        transport: &DebugServerTransport,
        pause_reason: PauseReason,
        conditional_breakpoint_error: Option<ErrorProto>,
    ) {
        let thread_id = current_thread_id();
        let (commands, requests) = mpsc::channel();
        self.threads.lock().paused_threads.insert(
            thread_id,
            PausedThreadState {
                depth: debug::call_stack_size(eval),
                commands,
            },
        );
        // A failure while this thread answers a request (an unported value) unwinds out of the
        // pause: the thread is no longer paused.
        struct Unpause<'h>(&'h ThreadHandler, i64);
        impl Drop for Unpause<'_> {
            fn drop(&mut self) {
                if std::thread::panicking() {
                    self.0.threads.lock().paused_threads.remove(&self.1);
                }
            }
        }
        let _unpause = Unpause(self, thread_id);
        // Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadHandler.java:411 ThreadHandler.getPausedThreadProto
        let thread_proto = PausedThread {
            id: thread_id,
            name: current_thread_name(),
            pause_reason: pause_reason as i32,
            location: event_helper::get_location_proto(Some(location)),
            conditional_breakpoint_error,
        };
        transport.post_event(&event_helper::thread_paused_event(thread_proto));
        // The values shown to the client while this thread is paused.
        let mut object_map: ThreadObjectMap<'v> = ThreadObjectMap::default();
        while let Ok(command) = requests.recv() {
            match command {
                Command::Resume => break,
                Command::ListFrames(reply) => {
                    let frames = list_frames_of(eval, location, &mut object_map);
                    let _ = reply.send(frames);
                }
                Command::GetChildren(value_id, reply) => {
                    let result = match object_map.get_value(value_id) {
                        None => Err(DebugRequestException(
                            "Couldn't retrieve children; object not found.".to_owned(),
                        )),
                        Some(value) => Ok(get_children(&mut object_map, value, eval.heap())),
                    };
                    let _ = reply.send(result);
                }
                Command::Evaluate(statement, reply) => {
                    let result = match do_evaluate(eval, location, &statement) {
                        Ok(value) => Ok(get_value_proto(
                            &mut object_map,
                            "Evaluation result",
                            DebugObject::Value(value),
                        )),
                        Err(message) => Err(DebugRequestException(message)),
                    };
                    let _ = reply.send(result);
                }
            }
        }
        transport.post_event(&event_helper::thread_continued_event(thread_id));
    }

    // Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadHandler.java:348 ThreadHandler.shouldPauseCurrentThread
    fn should_pause_current_thread(
        &self,
        eval: &mut Evaluator<'_, '_, '_>,
        location: &DebugLocation,
    ) -> Result<Option<PauseReason>, String> {
        let thread_id = current_thread_id();
        match self.state() {
            DebuggerState::AllThreadsPaused => return Ok(Some(PauseReason::AllThreadsPaused)),
            DebuggerState::Initializing => return Ok(Some(PauseReason::Initializing)),
            DebuggerState::Running => {}
        }
        if self.threads_to_pause.lock().contains(&thread_id) {
            return Ok(Some(PauseReason::PauseThreadRequest));
        }
        if self.has_breakpoint_matched_at_location(eval, location)? {
            return Ok(Some(PauseReason::HitBreakpoint));
        }
        let depth = debug::call_stack_size(eval);
        let threads = self.threads.lock();
        if let Some(ready_to_pause) = threads.stepping_threads.get(&thread_id) {
            if ready_to_pause(depth) {
                return Ok(Some(PauseReason::Stepping));
            }
        }
        Ok(None)
    }

    /// Returns true if there's a breakpoint at the current location, with a satisfied condition
    /// if relevant.
    // Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadHandler.java:380 ThreadHandler.hasBreakpointMatchedAtLocation
    fn has_breakpoint_matched_at_location(
        &self,
        eval: &mut Evaluator<'_, '_, '_>,
        location: &DebugLocation,
    ) -> Result<bool, String> {
        // breakpoints is volatile, so taking a local copy
        let breakpoints = self.breakpoints.read().clone();
        if breakpoints.is_empty() {
            return Ok(false);
        }
        let Some(breakpoint) = breakpoints.get(&(location.file.clone(), location.line as u32))
        else {
            return Ok(false);
        };
        let condition = &breakpoint.expression;
        if condition.is_empty() {
            return Ok(true);
        }
        // Starlark.truth(doEvaluate(thread, condition)); an error is a ConditionalBreakpointException.
        do_evaluate(eval, location, condition).map(|v| v.to_bool())
    }
}

/// The frames of the paused thread, innermost first.
// Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadHandler.java:239 ThreadHandler.listFrames
fn list_frames_of<'v>(
    eval: &mut Evaluator<'v, '_, '_>,
    current: &DebugLocation,
    object_map: &mut ThreadObjectMap<'v>,
) -> Vec<Frame> {
    let frames = debug::frames(eval, current);
    let mut locals_by_call = debug::frame_locals(eval);
    let live_file = live_file_of(&frames);
    let mut result = Vec::with_capacity(frames.len());
    for frame in &frames {
        // Java: com/google/devtools/build/lib/starlarkdebug/server/DebugEventHelper.java:144 DebugEventHelper.getScopes
        let (locals, module_vars) = match frame.kind {
            // Frame.getLocals of a non-StarlarkFunction is empty, and it has no module.
            DebugFrameKind::Native => (Vec::new(), Vec::new()),
            DebugFrameKind::TopLevel | DebugFrameKind::Starlark { .. } => {
                let locals = match frame.kind {
                    DebugFrameKind::Starlark { call_index } => locals_by_call
                        .get_mut(call_index)
                        .and_then(Option::take)
                        .unwrap_or_default(),
                    _ => top_level_locals(eval, frame.location.as_ref()),
                };
                let file = frame.location.as_ref().map(|l| l.file.as_str());
                (locals, module_globals(eval, file, live_file.as_deref()))
            }
        };
        result.push(event_helper::get_frame_proto(
            object_map,
            &frame.function_name,
            frame.location.as_ref(),
            locals,
            module_vars,
        ));
    }
    result
}

/// The locals of the toplevel function: the names a `.bzl` file's `load` statements bind
/// file-locally (Java `Resolver.java:1170`), in binding order, once bound, then its
/// comprehension variables in scope (starlark patch 0073).
// Java: net/starlark/java/eval/StarlarkThread.java:203 StarlarkThread.Frame.getLocals
fn top_level_locals<'v>(
    eval: &mut Evaluator<'v, '_, '_>,
    location: Option<&DebugLocation>,
) -> Vec<(String, Value<'v>)> {
    let mut locals: Vec<(String, Value<'v>)> = Vec::new();
    if let Some(location) = location {
        for name in debug::load_bound_of_file(&location.file) {
            // A load binding is private in the executing module.
            if let Some(value) = private_value(eval, &name) {
                locals.push((name, value));
            }
        }
    }
    for (name, value) in debug::top_level_locals(eval) {
        // Java `buildKeepingLast`: a later binding of a name keeps the first one's place.
        match locals.iter_mut().find(|(n, _)| *n == name) {
            Some(entry) => entry.1 = value,
            None => locals.push((name, value)),
        }
    }
    locals
}

/// The file whose top level the thread executes (the bottom frame is its top-level frame),
/// `None` for a function called from Rust (a rule implementation).
fn live_file_of(frames: &[debug::DebugFrame]) -> Option<String> {
    frames
        .last()
        .filter(|f| f.kind == DebugFrameKind::TopLevel)
        .and_then(|f| f.location.as_ref())
        .map(|l| l.file.clone())
}

/// `((StarlarkFunction) frame.getFunction()).getModule().getGlobals()`: the bindings of the
/// module the frame's code belongs to (private ones included; names a `load` binds file-locally
/// excluded), in binding order; the module being executed when that is the file at the bottom
/// of the stack, else the frozen module recorded for the file followed by the names the
/// debugger's statements bound in it this command ([`debug::debug_bindings_of_file`]).
// Java: net/starlark/java/eval/Module.java:216 Module.getGlobals
fn module_globals<'v>(
    eval: &mut Evaluator<'v, '_, '_>,
    file: Option<&str>,
    live_file: Option<&str>,
) -> Vec<(String, Value<'v>)> {
    let Some(file) = file else {
        return Vec::new();
    };
    if Some(file) == live_file {
        let load_bound = debug::load_bound_of_file(file);
        let module = eval.module();
        let names: Vec<(String, bool)> = module
            .names_and_visibilities()
            .filter(|(name, _)| !load_bound.iter().any(|l| l == name.as_str()))
            .map(|(name, vis)| {
                (
                    name.as_str().to_owned(),
                    vis == starlark_syntax::syntax::ast::Visibility::Public,
                )
            })
            .collect();
        let mut result = Vec::with_capacity(names.len());
        for (name, public) in names {
            let value = if public {
                eval.module().get(&name)
            } else {
                // PORT: a live module exposes only its public values; a private one (`_x`, or a
                // BUILD file's load binding) is read by evaluating its name in the module
                // (starlark patch 0072), as a debugger statement is.
                private_value(eval, &name)
            };
            if let Some(value) = value {
                result.push((name, value));
            }
        }
        return result;
    }
    let mut globals: Vec<(String, Value<'v>)> = match debug::module_of_file(file) {
        Some(frozen) => frozen
            .java_globals()
            .filter_map(|name| {
                frozen.java_get_global(name.as_str()).map(|v| {
                    (
                        name.as_str().to_owned(),
                        blaze_starlark::eval::frozen_into(eval.module(), &v),
                    )
                })
            })
            .collect(),
        None => Vec::new(),
    };
    for (name, value) in debug::debug_bindings_of_file(file) {
        globals.push((
            name,
            blaze_starlark::eval::frozen_into(eval.module(), &value),
        ));
    }
    globals
}

/// A value bound by a debugger statement in a frozen module, as a frozen value every thread can
/// use: None, a bool, an int, a float, a string, a tuple of these (copied onto `heap`), or a
/// value already frozen (the module's or a predeclared one; `heap` references their heaps).
/// `Err` is the type of a value that cannot be frozen on its own (a list, a dict, a function
/// the statement defined, ...).
fn shareable_value(v: Value, heap: &starlark::values::FrozenHeap) -> Result<FrozenValue, String> {
    if v.is_none() {
        return Ok(FrozenValue::new_none());
    }
    if let Some(b) = v.unpack_bool() {
        return Ok(FrozenValue::new_bool(b));
    }
    if let Some(s) = v.unpack_str() {
        return Ok(heap.alloc_str(s).to_frozen_value());
    }
    if v.get_type() == "int" {
        if let Some(i) = v.unpack_i32() {
            return Ok(heap.alloc(i));
        }
        if let Ok(i) = <i64 as starlark::values::UnpackValue>::unpack_value_err(v) {
            return Ok(heap.alloc(i));
        }
        // Review round 4 S3: an int beyond 64 bits is copied too.
        if let Ok(i) = <num_bigint::BigInt as starlark::values::UnpackValue>::unpack_value_err(v) {
            return Ok(heap.alloc(i));
        }
    }
    if let Some(f) = v.downcast_ref::<starlark::values::float::StarlarkFloat>() {
        return Ok(heap.alloc(f.0));
    }
    if let Some(t) = starlark::values::tuple::TupleRef::from_value(v) {
        let elements = t
            .content()
            .iter()
            .map(|e| shareable_value(*e, heap))
            .collect::<Result<Vec<_>, _>>()?;
        return Ok(heap.alloc(starlark::values::tuple::AllocTuple(elements)));
    }
    if let Some(frozen) = v.unpack_frozen() {
        return Ok(frozen);
    }
    Err(v.get_type().to_owned())
}

/// What a debugger statement evaluated in the frozen module of `file` binds there (ruling of
/// 2026-12-03 on K-1): a new name goes into the per-command table, every thread sees it
/// ([`debug::bind_in_frozen_module`]). Java's module is mutable and shared; here it is frozen:
/// rebinding one of its globals (its running code would go on reading the old value) and
/// binding a value that cannot be frozen on its own are refused with an error to the client,
/// and then nothing is bound (declared deviations).
fn bind_in_frozen_module(
    file: &str,
    heaps: &[starlark::values::FrozenHeapRef],
    before: &[(String, Value)],
    after: &[(String, Value)],
) -> Result<(), String> {
    let Some(module) = debug::module_of_file(file) else {
        return Ok(());
    };
    let own: Vec<String> = module
        .java_globals()
        .map(|n| n.as_str().to_owned())
        .collect();
    for (name, old) in before {
        if !own.contains(name) {
            continue;
        }
        let same = after
            .iter()
            .find(|(n, _)| n == name)
            .is_some_and(|(_, v)| v.ptr_eq(*old));
        if !same {
            return Err(format!(
                "Blaze does not support rebinding '{name}' of the frozen module of {file} from \
                 the debugger: the module's running code would keep the old value (declared \
                 deviation)"
            ));
        }
    }
    // The heaps that own what the statement can reach (review round 4, K-1): the module's, and
    // those the evaluator gives (`Evaluator::debugger_statement_heaps`: the `Globals` the
    // statement was compiled against, every heap its module and heap reference).
    let heap = starlark::values::FrozenHeap::new();
    heap.add_reference(module.frozen_heap());
    for h in heaps {
        heap.add_reference(h);
    }
    let mut bound = Vec::new();
    for (name, value) in after {
        if own.contains(name) {
            continue;
        }
        if before
            .iter()
            .any(|(n, old)| n == name && old.ptr_eq(*value))
        {
            continue;
        }
        match shareable_value(*value, &heap) {
            Ok(frozen) => bound.push((name.clone(), frozen)),
            Err(ty) => {
                return Err(format!(
                    "Blaze does not support binding '{name}' to a value of type '{ty}' in the \
                     frozen module of {file} from the debugger: only a value that can be frozen \
                     on its own (None, a bool, an int, a float, a string, a tuple of these, or a \
                     value of a loaded module) is shared with other threads (declared deviation)"
                ));
            }
        }
    }
    let heap = heap.into_ref();
    for (name, frozen) in bound {
        // SAFETY: `heap` owns the copies (None, bools, ints, floats, strings, tuples: everything
        // a statement's compiled code allocates on its module's own frozen heap that is kept)
        // and references every heap owning another frozen value the statement can reach: the
        // frozen module's (and so those of the modules it loaded), the `Globals` it was compiled
        // against, and every heap the evaluator's module and heap reference, which a builtin
        // must reference to hand out another heap's frozen value
        // (`OwnedFrozenValue::owned_value` / `owned_frozen_value`).
        let owned = unsafe { starlark::values::OwnedFrozenValue::new(heap.clone(), frozen) };
        debug::bind_in_frozen_module(file, &name, owned);
    }
    Ok(())
}

/// Marks this thread as servicing a client request while it lives (Java
/// `servicingEvalRequest`): the debugger's own statements never pause.
struct Servicing(bool);

impl Servicing {
    fn start() -> Servicing {
        Servicing(SERVICING_EVAL_REQUEST.with(|s| s.replace(true)))
    }
}

impl Drop for Servicing {
    fn drop(&mut self) {
        SERVICING_EVAL_REQUEST.with(|s| s.set(self.0));
    }
}

/// The value of the live module's private binding `name` (`None` when it has none yet).
fn private_value<'v>(eval: &mut Evaluator<'v, '_, '_>, name: &str) -> Option<Value<'v>> {
    let _servicing = Servicing::start();
    let ast = AstModule::parse("<debug eval>", name.to_owned(), &FileKind::Bzl.dialect()).ok()?;
    eval.eval_statements_in_module(ast, None)
        .ok()
        .map(|(v, _)| v)
}

/// Evaluates `content` as a new file in the module of the innermost Starlark function: it sees
/// that module's globals and predeclared names, not the frame's locals, and its assignments
/// become globals of that module (starlark patch 0072).
///
/// The statement is first parsed and resolved by Java's front end against that module's
/// globals and predeclared names, which gives Java's errors (`name 'x' is not defined` for a
/// name that is only a local of the frame). An evaluation error is Java's
/// `EvalException.getMessageWithStack()`: the paused thread's frames, then those of the
/// statement (its top level is `<toplevel>` of `<debug eval>`).
// Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadHandler.java:307 ThreadHandler.doEvaluate
fn do_evaluate<'v>(
    eval: &mut Evaluator<'v, '_, '_>,
    current: &DebugLocation,
    content: &str,
) -> Result<Value<'v>, String> {
    let _servicing = Servicing::start();
    // TODO(adonovan): opt: don't parse and resolve the expression every time we hit a breakpoint
    // (!).
    let frames = debug::frames(eval, current);
    let live_file = live_file_of(&frames);
    // TODO(adonovan): the module or call frame should be a parameter to doEvaluate.
    // Module.ofInnermostEnclosingStarlarkFunction(thread): the module of the paused statement.
    let globals = module_globals(eval, Some(&current.file), live_file.as_deref());
    let names: Vec<String> = globals.iter().map(|(n, _)| n.clone()).collect();
    let predeclared = debug::predeclared_of_file(&current.file);
    debug::check_statement(content, &names, predeclared.as_ref())?;
    let ast = AstModule::parse("<debug eval>", content.to_owned(), &FileKind::Bzl.dialect())
        .map_err(|e| blaze_starlark::error::EvalError::from_starlark(&e).message)?;
    // The call-stack entries of the paused thread (the bottom one, its top level or the call
    // from Rust, aside).
    let paused_entries = eval.call_stack_count().saturating_sub(1);
    let live = Some(current.file.as_str()) == live_file.as_deref();
    let result = if live {
        eval.eval_statements_in_module(ast, None)
    } else {
        // The module's client data (Java `Module.getClientData`): a function the statement
        // defines belongs to that module (`<function f from //pkg:file.bzl>`).
        let extra = debug::module_of_file(&current.file)
            .and_then(|m| m.owned_extra_value())
            .map(|v| blaze_starlark::eval::frozen_into(eval.module(), &v))
            .unwrap_or_else(Value::new_none);
        eval.eval_statements_in_module_with_extra(ast, Some(globals.as_slice()), Some(extra))
    };
    match result {
        Ok((value, after)) => {
            if !live {
                let heaps = eval
                    .debugger_statement_heaps()
                    .map_err(|e| blaze_starlark::error::EvalError::from_starlark(&e).message)?;
                bind_in_frozen_module(&current.file, &heaps, &globals, &after)?;
            }
            Ok(value)
        }
        Err(e) => Err(message_with_stack(&e, &frames, paused_entries)),
    }
}

/// Java `EvalException.getMessageWithStack()` of an error raised by a debugger statement: the
/// stack is the paused thread's frames (outermost first, each at its current location) and then
/// the frames of the statement, whose top level is `<toplevel>` (Java runs it as a file).
// Java: net/starlark/java/eval/EvalException.java:201 EvalException.formatCallStack
fn message_with_stack(
    e: &starlark::Error,
    paused: &[debug::DebugFrame],
    paused_entries: usize,
) -> String {
    let mut error = blaze_starlark::error::EvalError::from_starlark(e);
    if error.kind != blaze_starlark::error::EvalErrorKind::Eval
        && error.kind != blaze_starlark::error::EvalErrorKind::StackOverflow
    {
        return error.message_with_stack();
    }
    // `EvalError::from_starlark` makes one entry per call-stack frame but the first when that
    // one has no call site (a call from Rust, or the statement's own top level when the thread
    // paused at a file's top level), plus one for the innermost callee. Those of the paused
    // thread's entries come first; the next one is the statement's top level.
    let frames = &e.call_stack().frames;
    let skipped_first = frames.first().is_some_and(|f| f.location.is_none());
    let own = (paused_entries + 1).saturating_sub(usize::from(skipped_first));
    if own > error.callstack.len() {
        return error.message_with_stack();
    }
    let mut callstack: Vec<blaze_starlark::error::StackEntry> = paused
        .iter()
        .rev()
        .map(|f| blaze_starlark::error::StackEntry {
            name: f.function_name.clone(),
            location: f
                .location
                .as_ref()
                .map(|l| blaze_starlark::error::Location {
                    file: l.file.clone(),
                    line: l.line as usize,
                    column: l.column as usize,
                }),
            source_line: None,
        })
        .collect();
    let mut statement = error.callstack.split_off(own);
    if let Some(first) = statement.first_mut() {
        first.name = debug::TOP_LEVEL.to_owned();
    }
    callstack.extend(statement);
    error.callstack = callstack;
    error.message_with_stack()
}

#[cfg(test)]
mod tests {
    use super::bind_in_frozen_module;

    /// On an evaluation helper thread the debugger sees its caller's thread: the same id and
    /// name, and the id is the profiler's.
    // PORT: no Java counterpart (Java evaluates on the caller's thread).
    #[test]
    fn evaluation_thread_has_the_callers_debugger_id_and_name() {
        let caller_id = super::current_thread_id();
        let caller_name = super::current_thread_name();
        assert_eq!(
            caller_id,
            blaze_util::profiler::thread_metadata::current_thread_id()
        );
        let on_helper = blaze_starlark::eval::run_on_evaluation_thread(|| {
            (
                super::current_thread_id(),
                super::current_thread_name(),
                blaze_util::profiler::thread_metadata::current_thread_id(),
            )
        });
        assert_eq!(on_helper, (caller_id, caller_name, caller_id));
    }
    use blaze_starlark::debug::{self, DebugLocation, Debugger};
    use blaze_starlark::loader::LoadMap;
    use starlark::environment::{FrozenModule, Module};
    use starlark::eval::{Evaluator, FileLoader};
    use starlark::values::list::AllocList;
    use std::sync::Arc;

    struct NoDebugger;

    impl Debugger for NoDebugger {
        fn before(&self, _: &mut Evaluator<'_, '_, '_>, _: &DebugLocation) {}
        fn close(&self) {}
    }

    const FILE: &str = "/ws/pkg/defs.bzl";

    fn defs_module() -> FrozenModule {
        Module::with_temp_heap(|m| {
            m.set("g", m.heap().alloc(1));
            m.freeze()
        })
        .unwrap()
    }

    /// The per-command table of K-1 (ruling of 2026-12-03): a name a debugger statement binds in
    /// a frozen module, evaluated on one thread's heap, is seen from another evaluator and by a
    /// later `load`; rebinding one of the module's globals and binding a value that cannot be
    /// frozen on its own are refused, and then nothing of the statement is bound.
    #[test]
    fn debugger_bindings_in_a_frozen_module() {
        debug::set_debugger(Some(Arc::new(NoDebugger)));
        let defs = defs_module();
        debug::register_module(FILE, &defs);

        // The statement `y = "s"; t = (1, "u")` evaluated on one evaluator's heap.
        Module::with_temp_heap(|m| {
            let g = blaze_starlark::eval::frozen_into(&m, &defs.get("g").unwrap());
            let before = vec![("g".to_owned(), g)];
            let after = vec![
                ("g".to_owned(), g),
                ("y".to_owned(), m.heap().alloc_str("s").to_value()),
                ("t".to_owned(), m.heap().alloc((1, "u"))),
                // An int beyond 64 bits (review round 4): copied, not refused.
                (
                    "b".to_owned(),
                    m.heap().alloc(num_bigint::BigInt::from(1u128 << 70)),
                ),
            ];
            assert_eq!(bind_in_frozen_module(FILE, &[], &before, &after), Ok(()));
        });

        // Seen from another evaluator (heap), with values that outlive the first heap.
        Module::with_temp_heap(|m| {
            let names: Vec<String> = debug::debug_bindings_of_file(FILE)
                .iter()
                .map(|(n, v)| format!("{n}={}", blaze_starlark::eval::frozen_into(&m, v).to_repr()))
                .collect();
            assert_eq!(
                names,
                ["y=\"s\"", "t=(1, \"u\")", "b=1180591620717411303424"]
            );
        });

        // A later `load` reads the module with the table's names.
        let mut loads = LoadMap::new();
        loads.insert(":defs.bzl", defs.clone());
        let loaded = loads.load(":defs.bzl").unwrap();
        assert_eq!(loaded.get("y").unwrap().value().to_repr(), "\"s\"");
        assert_eq!(loaded.get("g").unwrap().value().to_repr(), "1");

        // Refused: rebinding `g`, and a list; nothing of either statement is bound.
        Module::with_temp_heap(|m| {
            let g = blaze_starlark::eval::frozen_into(&m, &defs.get("g").unwrap());
            let before = vec![("g".to_owned(), g)];
            let rebinding = vec![
                ("g".to_owned(), m.heap().alloc(5)),
                ("z".to_owned(), m.heap().alloc(1)),
            ];
            let err = bind_in_frozen_module(FILE, &[], &before, &rebinding).unwrap_err();
            assert!(
                err.starts_with("Blaze does not support rebinding 'g' of the frozen module of"),
                "{err}"
            );
            let list = vec![
                ("g".to_owned(), g),
                ("z".to_owned(), m.heap().alloc(1)),
                ("l".to_owned(), m.heap().alloc(AllocList([1, 2]))),
            ];
            let err = bind_in_frozen_module(FILE, &[], &before, &list).unwrap_err();
            assert!(
                err.starts_with("Blaze does not support binding 'l' to a value of type 'list'"),
                "{err}"
            );
        });
        let names: Vec<String> = debug::debug_bindings_of_file(FILE)
            .into_iter()
            .map(|(n, _)| n)
            .collect();
        assert_eq!(names, ["y", "t", "b"]);

        // The table belongs to the command: it goes with its debugger.
        debug::set_debugger(None);
        assert!(debug::debug_bindings_of_file(FILE).is_empty());
    }
}
