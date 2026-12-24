//! Ports of `query2/aquery/ActionGraphProtoOutputFormatterCallback.java` and
//! `query2/aquery/AqueryThreadsafeCallback.java`.

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use blaze_actions::actions::action::Action;
use blaze_actions::skyframe::actiongraph::v2::action_graph_dump::{
    ActionGraphDump, ActionGraphDumpError, AqueryActionFilter as AqueryActionFilterTrait,
    DumpedTarget,
};
use blaze_actions::skyframe::actiongraph::v2::aquery_output_handler::{
    AqueryOutputHandler, MonolithicOutputHandler, OutputType,
};
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_events::ExtendedEventHandler;
use blaze_optdefs::command::aquery_options::AqueryOptions;
use blaze_protos::JavaMessage;
use blaze_protos::analysis;
use blaze_protos::text_format::message_to_string;
use blaze_query::query::output::output_formatter::OutputStream;
use blaze_query_engine::callback::{
    IoExceptionSlot, OutputFormatterError, output_formatter_callback_process,
};
use blaze_query_engine::{
    Callback, InterruptedException, OutputFormatterCallback, QueryError,
    ThreadSafeOutputFormatterCallback,
};
use blaze_skyframe::WalkableGraph;
use blaze_util::concurrent::blocking_queue::{BlockingQueue, LinkedBlockingQueue};
use blaze_util::concurrent::executor::ExecutorService;
use blaze_util::concurrent::fork_join_pool::{
    Callable, ExecutionCause, ForkJoinPool, GetError, InterruptibleTask,
};
use blaze_util::concurrent::interruptible_wait::Monitor;
use blaze_util::concurrent::named_fork_join_pool::new_named_pool;
use blaze_util::concurrent::throwable::Throwable;
use blaze_util::profiler::{Profiler, ProfilerTask};
use blaze_util::string_encoding::latin1_encode_lossy;
use blaze_util::thread_interrupt::ThreadInterrupt;

use crate::aquery::action_graph_query_environment::{
    ActionGraphQueryEnvironment, KeyedConfiguredTargetValue, get_aspect_values_in,
};
use crate::aquery::aquery_action_filter::AqueryActionFilter;
use crate::post_analysis_query_environment::NamedThreadSafeOutputFormatterCallback;

/// `java.io.PrintStream` over the query output stream.
pub struct PrintStream(pub OutputStream);

impl Write for PrintStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().write(buf)
    }

    /// One Java `write(byte[])` call: the whole buffer under one lock of the stream.
    fn write_all(&mut self, buf: &[u8]) -> std::io::Result<()> {
        self.0.lock().write_all(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.lock().flush()
    }
}

/// Default output callback for aquery, prints proto output.
// Java: com/google/devtools/build/lib/query2/aquery/ActionGraphProtoOutputFormatterCallback.java:49 ActionGraphProtoOutputFormatterCallback
pub struct ActionGraphProtoOutputFormatterCallback<'a> {
    // AqueryThreadsafeCallback
    // Java: com/google/devtools/build/lib/query2/aquery/AqueryThreadsafeCallback.java:24 AqueryThreadsafeCallback
    #[allow(dead_code)]
    event_handler: Arc<dyn ExtendedEventHandler>,
    options: &'a AqueryOptions,
    accessor: &'a ActionGraphQueryEnvironment,
    // ActionGraphProtoOutputFormatterCallback
    output_type: OutputType,
    /// PORT: Java's dump keeps the filter object it is given (ActionGraphDump.java:71), and the
    /// dump's tasks outlive this borrow, so the dump gets a shared copy of the (immutable)
    /// filter.
    action_filters: Arc<AqueryActionFilter>,
    aquery_output_handler: Option<AqueryOutputHandlerRef>,
    /// PORT: Java has no such field; it stands for "processOutput has run", the check that
    /// building the dump here (not in the constructor, as Java does) happens once. Atomic because
    /// the callback is `Sync` in Rust.
    processed: AtomicBool,
    io_exception: IoExceptionSlot,
}

impl<'a> ActionGraphProtoOutputFormatterCallback<'a> {
    // Java: com/google/devtools/build/lib/query2/aquery/ActionGraphProtoOutputFormatterCallback.java:63 ActionGraphProtoOutputFormatterCallback.<init>
    pub fn new(
        event_handler: Arc<dyn ExtendedEventHandler>,
        options: &'a AqueryOptions,
        out: Option<OutputStream>,
        accessor: &'a ActionGraphQueryEnvironment,
        output_type: OutputType,
        action_filters: &'a AqueryActionFilter,
    ) -> Self {
        ActionGraphProtoOutputFormatterCallback {
            event_handler,
            options,
            accessor,
            output_type,
            action_filters: Arc::new(action_filters.clone()),
            aquery_output_handler: out.map(|out| construct_aquery_output_handler(output_type, out)),
            processed: AtomicBool::new(false),
            io_exception: IoExceptionSlot::new(),
        }
    }

    // Java: com/google/devtools/build/lib/query2/aquery/ActionGraphProtoOutputFormatterCallback.java:152 ActionGraphProtoOutputFormatterCallback.processOutputInParallel
    fn process_output_in_parallel(
        &self,
        aquery_consuming_output_handler: &Arc<StreamedConsumingOutputHandler>,
        action_graph_dump: &Arc<ActionGraphDump>,
        partial_result: &[KeyedConfiguredTargetValue],
    ) -> Result<(), OutputFormatterError> {
        // The profiler block of ActionGraphProtoOutputFormatterCallback.java:156.
        let _c = Profiler::instance().profile(ProfilerTask::INFO, "process partial result");
        // Enabling includeParamFiles should enable includeCommandline by default.
        // PORT: skipped (no reader after this write in the command: the dump took the value in its constructor (ActionGraphProtoOutputFormatterCallback.java:76), AqueryProcessor.java:95 reads it before, and the text and summary callbacks, its other readers, are not used in the same command): options.includeCommandline |= options.includeParamFiles (ActionGraphProtoOutputFormatterCallback.java:158)
        process_tasks_in_parallel(
            aquery_consuming_output_handler,
            runtime_available_processors(),
            || self.to_tasks(action_graph_dump, partial_result),
        )
    }

    // Java: com/google/devtools/build/lib/query2/aquery/ActionGraphProtoOutputFormatterCallback.java:190 ActionGraphProtoOutputFormatterCallback.toTasks
    fn to_tasks(
        &self,
        action_graph_dump: &Arc<ActionGraphDump>,
        values: &[KeyedConfiguredTargetValue],
    ) -> Vec<Callable<Result<(), TaskException>>> {
        let mut tasks: Vec<Callable<Result<(), TaskException>>> = Vec::with_capacity(values.len());
        for value in values {
            let task = AqueryOutputTask {
                action_graph_dump: action_graph_dump.clone(),
                use_aspects: self.options.use_aspects,
                graph: self.accessor.get_graph().clone(),
                configured_target_value: value.clone(),
            };
            tasks.push(Box::new(move || task.call()));
        }
        tasks
    }
}

/// The output task of one configured target value.
// Java: com/google/devtools/build/lib/query2/aquery/ActionGraphProtoOutputFormatterCallback.java:198 ActionGraphProtoOutputFormatterCallback.AqueryOutputTask
// PORT: skipped (rust-idiom): the task is a struct literal in to_tasks: ActionGraphProtoOutputFormatterCallback.AqueryOutputTask.<init>
struct AqueryOutputTask {
    /// PORT: Java's inner class reads the callback's `actionGraphDump`, `options.useAspects` and
    /// `accessor`; a task here owns shared handles of them (its run outlives a borrow).
    action_graph_dump: Arc<ActionGraphDump>,
    use_aspects: bool,
    graph: Arc<dyn WalkableGraph>,
    configured_target_value: KeyedConfiguredTargetValue,
}

impl AqueryOutputTask {
    // Java: com/google/devtools/build/lib/query2/aquery/ActionGraphProtoOutputFormatterCallback.java:207 ActionGraphProtoOutputFormatterCallback.AqueryOutputTask.call
    fn call(&self) -> Result<(), TaskException> {
        process_single_entry(
            &self.action_graph_dump,
            self.use_aspects,
            &*self.graph,
            &self.configured_target_value,
        )
        .map_err(TaskException::from)
    }
}

// Java: com/google/devtools/build/lib/query2/aquery/ActionGraphProtoOutputFormatterCallback.java:134 ActionGraphProtoOutputFormatterCallback.processSingleEntry
fn process_single_entry(
    action_graph_dump: &ActionGraphDump,
    use_aspects: bool,
    graph: &dyn WalkableGraph,
    configured_target_value: &KeyedConfiguredTargetValue,
) -> Result<(), ActionGraphDumpError> {
    let configured_target = configured_target_value.get_configured_target();
    if !matches!(configured_target, ConfiguredTarget::Rule(_)) {
        // We have to include non-rule values in the graph to visit their dependencies, but
        // they don't have any actions to print out.
        return Ok(());
    }
    // actionGraphDump.dumpConfiguredTarget(...), ported in blaze_actions
    // (ActionGraphDump.java:319): the target's getLabel() for the filter (:325), and its actual
    // target (dumpSingleAction: configuredTarget.getActual(), :164), which dumpSingleAction
    // checks only after the filters (:166).
    let dumped_target = DumpedTarget {
        label: configured_target.get_label().to_string(),
        actual_rule: crate::buildtool::aquery_processor::dumped_rule_target(
            &configured_target.get_actual(),
        ),
    };
    let actions: Vec<Arc<dyn Action>> = configured_target_value.get_actions().to_vec();
    action_graph_dump.dump_configured_target(&dumped_target, &actions)?;
    if use_aspects {
        // accessor.getAspectValues(configuredTargetValue)
        for aspect_value in get_aspect_values_in(graph, configured_target_value) {
            // actionGraphDump.dumpAspect(aspectValue, configuredTargetValue), ported in
            // blaze_actions (ActionGraphDump.java:298). (ConfiguredTarget configuredTarget =
            // configuredTargetValue.getConfiguredTarget(); its label and the actual target's
            // rule class are `dumped_target`.)
            let aspect_actions: Option<Vec<Arc<dyn Action>>> =
                aspect_value.as_ref().map(|v| v.get_actions().to_vec());
            action_graph_dump.dump_aspect(aspect_actions.as_deref(), &dumped_target)?;
        }
    }
    Ok(())
}

/// The output handler `constructAqueryOutputHandler` makes, with its class: Java's callers ask
/// `instanceof AqueryConsumingOutputHandler` of the `AqueryOutputHandler` it returns.
#[derive(Clone)]
pub enum AqueryOutputHandlerRef {
    StreamedConsuming(Arc<StreamedConsumingOutputHandler>),
    Monolithic(Arc<MonolithicOutputHandler<PrintStream>>),
}

impl AqueryOutputHandlerRef {
    /// The handler, as the dump holds it.
    pub fn as_output_handler(&self) -> Arc<dyn AqueryOutputHandler + Send + Sync> {
        match self {
            AqueryOutputHandlerRef::StreamedConsuming(h) => h.clone(),
            AqueryOutputHandlerRef::Monolithic(h) => h.clone(),
        }
    }

    /// `aqueryOutputHandler instanceof AqueryConsumingOutputHandler`
    /// (AqueryConsumingOutputHandler.java:19): the handler, if it is one.
    /// `StreamedConsumingOutputHandler` is the only implementation at the pin.
    pub fn as_consuming(&self) -> Option<&Arc<StreamedConsumingOutputHandler>> {
        match self {
            AqueryOutputHandlerRef::StreamedConsuming(h) => Some(h),
            AqueryOutputHandlerRef::Monolithic(_) => None,
        }
    }

    /// `aqueryOutputHandler.close()`.
    pub fn close(&self) -> std::io::Result<()> {
        match self {
            AqueryOutputHandlerRef::StreamedConsuming(h) => h.close(),
            AqueryOutputHandlerRef::Monolithic(h) => h.close(),
        }
    }
}

/// `Runtime.getRuntime().availableProcessors()`.
fn runtime_available_processors() -> usize {
    blaze_optdefs::common::local_host_capacity::available_processors() as usize
}

// Arbitrarily chosen. Large enough for good performance, small enough not to cause OOMs.
// Java: com/google/devtools/build/lib/query2/aquery/ActionGraphProtoOutputFormatterCallback.java:51 ActionGraphProtoOutputFormatterCallback.BLOCKING_QUEUE_SIZE
static BLOCKING_QUEUE_SIZE: OnceLock<usize> = OnceLock::new();

/// `BLOCKING_QUEUE_SIZE`: a static of the class, so read once for the server.
fn blocking_queue_size() -> usize {
    *BLOCKING_QUEUE_SIZE.get_or_init(|| runtime_available_processors() * 2)
}

/// Constructs the output handler of an output type.
// Java: com/google/devtools/build/lib/query2/aquery/ActionGraphProtoOutputFormatterCallback.java:86 ActionGraphProtoOutputFormatterCallback.constructAqueryOutputHandler
pub fn construct_aquery_output_handler(
    output_type: OutputType,
    out: OutputStream,
) -> AqueryOutputHandlerRef {
    match output_type {
        OutputType::BINARY | OutputType::DELIMITED_BINARY | OutputType::TEXT => {
            AqueryOutputHandlerRef::StreamedConsuming(Arc::new(
                StreamedConsumingOutputHandler::new(
                    output_type,
                    out,
                    Box::new(LinkedBlockingQueue::with_capacity(blocking_queue_size())),
                ),
            ))
        }
        OutputType::JSON => AqueryOutputHandlerRef::Monolithic(Arc::new(
            MonolithicOutputHandler::new(PrintStream(out)),
        )),
    }
}

/// What a task of the aquery pools throws besides unchecked exceptions (which it throws by
/// panicking): Java's checked exceptions of `AqueryOutputTask.call`, of the consumer's `call`
/// and of the skyframe-state tasks.
#[derive(Clone, Debug)]
pub enum TaskException {
    /// `CommandLineExpansionException(message)`; every throw site at the pin uses the
    /// one-argument constructor, so it has no cause.
    CommandLineExpansion(String),
    /// `TemplateExpansionException("Failed to expand template", evalException)`
    /// (ActionGraphDump.java:290): the message of its `EvalException` cause.
    TemplateExpansion(String),
    Io(Arc<std::io::Error>),
    Interrupted,
}

impl From<ActionGraphDumpError> for TaskException {
    fn from(e: ActionGraphDumpError) -> TaskException {
        match e {
            ActionGraphDumpError::CommandLineExpansion(m) => TaskException::CommandLineExpansion(m),
            ActionGraphDumpError::TemplateExpansion(m) => TaskException::TemplateExpansion(m),
            ActionGraphDumpError::Io(e) => TaskException::Io(Arc::new(e)),
            ActionGraphDumpError::Interrupted => TaskException::Interrupted,
        }
    }
}

/// The cause of the `ExecutionException` a `future.get()` of the aquery pools throws.
#[derive(Clone, Debug)]
pub enum ExecutionFailure {
    /// The task threw a checked exception (it returned it).
    Checked(TaskException),
    /// The task threw an unchecked throwable (it panicked), or was cancelled.
    Unchecked(ExecutionCause),
}

/// `Throwables.getRootCause(executionException)` for an [`ExecutionFailure`].
#[derive(Debug)]
pub enum RootCause {
    CommandLineExpansion(String),
    Io(Arc<std::io::Error>),
    Interrupted,
    /// An unchecked throwable: `throwIfUnchecked` throws it.
    Unchecked(ExecutionCause),
    /// A checked exception of no class the catch blocks name: the `EvalException` at the root of
    /// a `TemplateExpansionException`.
    OtherChecked,
}

/// Guava's `Throwables.getRootCause(e)` of the `ExecutionException` over `failure`, as
/// ActionGraphProtoOutputFormatterCallback.java:173 and SequencedSkyframeExecutor.java:615 call
/// it.
///
/// PORT: Java walks every cause chain to its end; the port's exceptions keep no cause, so:
/// - A `TemplateExpansionException` is always made with its `EvalException` as cause
///   (ActionGraphDump.java:290), so Java's root is that `EvalException` or the end of the
///   `EvalException`'s own chain. The port keeps only the message and takes the `EvalException`
///   as the root. Where that chain ends in an exception the catch blocks handle (an
///   `IOException`, `InterruptedException` or `CommandLineExpansionException`,
///   ActionGraphProtoOutputFormatterCallback.java:174-181) Java handles it and the port throws
///   the `IllegalStateException` of :183 instead; where it ends in an unchecked exception Java
///   throws that and the port the `IllegalStateException`. No throw site of
///   TemplateDict.java:122-181 gives its `EvalException` a cause, but one out of the `map_each`
///   call can carry any.
/// - An unchecked exception a task throws is taken as its own root: the port's `Throwable` holds
///   no cause, so where Java finds a handled exception inside it (an `IOException` inside an
///   `IllegalStateException`, say) and handles it, the port throws the outer exception again.
/// - The chain of an `IOException` is not followed (an `io::Error` has no cause Java made).
pub fn get_root_cause(failure: ExecutionFailure) -> RootCause {
    match failure {
        ExecutionFailure::Checked(TaskException::CommandLineExpansion(m)) => {
            RootCause::CommandLineExpansion(m)
        }
        ExecutionFailure::Checked(TaskException::TemplateExpansion(_)) => RootCause::OtherChecked,
        ExecutionFailure::Checked(TaskException::Io(e)) => RootCause::Io(e),
        ExecutionFailure::Checked(TaskException::Interrupted) => RootCause::Interrupted,
        ExecutionFailure::Unchecked(cause) => RootCause::Unchecked(cause),
    }
}

/// `throwIfUnchecked(cause)` for an unchecked cause: throws it.
pub fn throw_unchecked(cause: ExecutionCause) -> ! {
    match cause {
        ExecutionCause::Cancellation => panic!("java.util.concurrent.CancellationException"),
        ExecutionCause::Thrown(throwable) => {
            let throwable = {
                let mut guard = throwable.lock();
                // A payload that cannot be copied is moved out and a placeholder left in the
                // future, which nothing reads after the catch block.
                guard.try_clone().unwrap_or_else(|| {
                    std::mem::replace(
                        &mut *guard,
                        Throwable::from_panic(Box::new("the throwable was thrown again")),
                    )
                })
            };
            throwable.rethrow()
        }
    }
}

/// `future.get()` of a task of the aquery pools: `Ok(Err(..))` is the `ExecutionException`, `Err`
/// the `InterruptedException` of the waiting thread.
fn get_future(
    future: &InterruptibleTask<Result<(), TaskException>>,
) -> Result<Result<(), ExecutionFailure>, blaze_util::thread_interrupt::InterruptedException> {
    match future.get() {
        Ok(Ok(())) => Ok(Ok(())),
        Ok(Err(e)) => Ok(Err(ExecutionFailure::Checked(e))),
        Err(GetError::Execution(e)) => Ok(Err(ExecutionFailure::Unchecked(e.cause))),
        Err(GetError::Interrupted(e)) => Err(e),
    }
}

/// The `try` block of `processOutputInParallel` (ActionGraphProtoOutputFormatterCallback.java:162-170)
/// and of `dumpSkyframeStateInParallel` (SequencedSkyframeExecutor.java:604-612): the consumer
/// submitted to `executor`, then the tasks (`to_tasks` runs after the submission, as
/// `toTasks(partialResult)` is an argument of `invokeAll` at
/// ActionGraphProtoOutputFormatterCallback.java:164), then the consumer stopped. `Ok(None)` when
/// all went through, `Ok(Some(..))` for the `ExecutionException` (the catch block's input), `Err`
/// for an `InterruptedException`.
///
/// PORT: as in Java, an `InterruptedException` from `invokeAll` (which cancels the tasks) or
/// from a `get` leaves without stopping the consumer, which stays waiting in `take` on a worker
/// of the pool after `shutdown` (ActionGraphProtoOutputFormatterCallback.java:163-186,
/// SequencedSkyframeExecutor.java:605-623).
pub fn run_tasks_with_consumer(
    executor: &ForkJoinPool,
    aquery_consuming_output_handler: &StreamedConsumingOutputHandler,
    to_tasks: impl FnOnce() -> Vec<Callable<Result<(), TaskException>>>,
) -> Result<Option<ExecutionFailure>, blaze_util::thread_interrupt::InterruptedException> {
    let consumer_future = executor.submit(aquery_consuming_output_handler.start_consumer());
    let futures = executor.invoke_all(to_tasks())?;
    for future in &futures {
        if let Err(failure) = get_future(future)? {
            return Ok(Some(failure));
        }
    }
    aquery_consuming_output_handler.stop_consumer(/* discard_remaining_tasks= */ false)?;
    // Get any possible exception from the consumer.
    if let Err(failure) = get_future(&consumer_future)? {
        return Ok(Some(failure));
    }
    Ok(None)
}

/// `finally { executor.shutdown(); }`.
pub struct ShutdownOnDrop(pub Arc<ForkJoinPool>);

impl Drop for ShutdownOnDrop {
    fn drop(&mut self) {
        self.0.shutdown();
    }
}

fn interrupted() -> OutputFormatterError {
    OutputFormatterError::Interrupted(InterruptedException::new())
}

/// `processOutputInParallel` from the pool on (ActionGraphProtoOutputFormatterCallback.java:159-186):
/// the pool of `parallelism` slots (Java passes `availableProcessors()`), the tasks through the
/// consumer, and the catch block's mapping of what they threw.
fn process_tasks_in_parallel(
    aquery_consuming_output_handler: &StreamedConsumingOutputHandler,
    parallelism: usize,
    to_tasks: impl FnOnce() -> Vec<Callable<Result<(), TaskException>>>,
) -> Result<(), OutputFormatterError> {
    let executor = new_named_pool("aquery", parallelism);
    let _finally = ShutdownOnDrop(executor.clone());
    let failure =
        match run_tasks_with_consumer(&executor, aquery_consuming_output_handler, to_tasks) {
            Ok(None) => return Ok(()),
            Ok(Some(failure)) => failure,
            Err(_) => return Err(interrupted()),
        };
    // catch (ExecutionException e): stopConsumer(true) at
    // ActionGraphProtoOutputFormatterCallback.java:172.
    aquery_consuming_output_handler
        .stop_consumer(/* discard_remaining_tasks= */ true)
        .map_err(|_| interrupted())?;
    Err(map_execution_failure(failure))
}

/// The catch block of `processOutputInParallel` after `stopConsumer(true)`: what it throws for
/// the `ExecutionException` over `failure` (it always throws).
fn map_execution_failure(failure: ExecutionFailure) -> OutputFormatterError {
    let cause = get_root_cause(failure);
    // ActionGraphProtoOutputFormatterCallback.java:174-179: (cause instanceof
    // CommandLineExpansionException || cause instanceof TemplateExpansionException); the second
    // cannot be a root cause (see get_root_cause).
    if let RootCause::CommandLineExpansion(message) = &cause {
        // This is kinda weird, but keeping it in line with the status quo for now.
        // TODO(b/266179316): Clean this up.
        return std::io::Error::other(message.clone()).into();
    }
    // ActionGraphProtoOutputFormatterCallback.java:180: throwIfInstanceOf(cause, IOException.class).
    if let RootCause::Io(e) = &cause {
        return OutputFormatterError::Io(e.clone());
    }
    // ActionGraphProtoOutputFormatterCallback.java:181: throwIfInstanceOf(cause,
    // InterruptedException.class).
    if let RootCause::Interrupted = &cause {
        return interrupted();
    }
    // ActionGraphProtoOutputFormatterCallback.java:182: throwIfUnchecked(cause).
    if let RootCause::Unchecked(c) = cause {
        throw_unchecked(c);
    }
    // ActionGraphProtoOutputFormatterCallback.java:183.
    panic!("IllegalStateException: Unexpected exception type: ")
}

/// `CodedOutputStream.writeUInt32NoTag` (a varint).
fn encode_varint(mut value: u64, out: &mut Vec<u8>) {
    loop {
        if value < 0x80 {
            out.push(value as u8);
            return;
        }
        out.push(((value & 0x7f) | 0x80) as u8);
        value >>= 7;
    }
}

/// `ActionGraphContainer` field numbers (Java `ActionGraphContainer.*_FIELD_NUMBER`).
mod field_number {
    pub const ARTIFACTS: u32 = 1;
    pub const ACTIONS: u32 = 2;
    pub const TARGETS: u32 = 3;
    pub const DEP_SET_OF_FILES: u32 = 4;
    pub const CONFIGURATION: u32 = 5;
    pub const ASPECT_DESCRIPTORS: u32 = 6;
    pub const RULE_CLASSES: u32 = 7;
    pub const PATH_FRAGMENTS: u32 = 8;
}

/// The `Message` of a print task: one of the eight element types of `ActionGraphContainer`, the
/// only messages the handler's `output*` methods take.
#[derive(Clone, Debug, PartialEq)]
pub enum PrintMessage {
    Artifact(analysis::Artifact),
    Action(analysis::Action),
    Target(analysis::Target),
    DepSetOfFiles(analysis::DepSetOfFiles),
    Configuration(analysis::Configuration),
    AspectDescriptor(analysis::AspectDescriptor),
    RuleClass(analysis::RuleClass),
    PathFragment(analysis::PathFragment),
}

macro_rules! with_message {
    ($message:expr, $m:ident => $body:expr) => {
        match $message {
            PrintMessage::Artifact($m) => $body,
            PrintMessage::Action($m) => $body,
            PrintMessage::Target($m) => $body,
            PrintMessage::DepSetOfFiles($m) => $body,
            PrintMessage::Configuration($m) => $body,
            PrintMessage::AspectDescriptor($m) => $body,
            PrintMessage::RuleClass($m) => $body,
            PrintMessage::PathFragment($m) => $body,
        }
    };
}

impl PrintMessage {
    /// `codedOutputStream.writeMessage(fieldNumber, message)`: the tag, then the message
    /// length-delimited.
    fn write_message(&self, field_number: u32, out: &mut Vec<u8>) {
        encode_varint(u64::from((field_number << 3) | 2), out);
        with_message!(self, m => m.write_delimited_to(out));
    }

    /// `message.toString()`: the text format.
    fn to_text(&self) -> String {
        with_message!(self, m => message_to_string(m))
    }
}

/// A printing task of the consumer.
// Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/PrintTask.java:40 PrintTask
#[derive(Debug, PartialEq)]
pub enum PrintTask {
    /// A task for the proto format.
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/PrintTask.java:44 PrintTask.ProtoPrintTask
    Proto {
        // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/PrintTask.java:46 PrintTask.ProtoPrintTask.message
        message: Option<PrintMessage>,
        // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/PrintTask.java:48 PrintTask.ProtoPrintTask.fieldNumber
        field_number: u32,
    },
    /// A task for the streamed_proto format.
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/PrintTask.java:67 PrintTask.StreamedProtoPrintTask
    StreamedProto {
        // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/PrintTask.java:69 PrintTask.StreamedProtoPrintTask.message
        message: Option<PrintMessage>,
        // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/PrintTask.java:71 PrintTask.StreamedProtoPrintTask.fieldNumber
        field_number: u32,
    },
    /// A task for the textproto format.
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/PrintTask.java:119 PrintTask.TextProtoPrintTask
    TextProto {
        // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/PrintTask.java:121 PrintTask.TextProtoPrintTask.message
        message: Option<PrintMessage>,
        // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/PrintTask.java:123 PrintTask.TextProtoPrintTask.messageLabel
        message_label: &'static str,
    },
}

impl PrintTask {
    /// `ProtoPrintTask.create(null, 0)`.
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/StreamedConsumingOutputHandler.java:45 StreamedConsumingOutputHandler.POISON_PILL
    fn poison_pill() -> PrintTask {
        PrintTask::Proto {
            message: None,
            field_number: 0,
        }
    }
}

// Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/PrintTask.java:54 PrintTask.ProtoPrintTask.print
// Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/PrintTask.java:59 PrintTask.ProtoPrintTask.print
fn proto_print_task_print(
    coded_output_stream: &CodedOutputStream,
    message: Option<&PrintMessage>,
    field_number: u32,
) -> std::io::Result<()> {
    let Some(message) = message else {
        panic!("NullPointerException");
    };
    coded_output_stream.write_message(field_number, message)
}

/// `(Artifact) message` and the like: the message if it is of the variant `f` picks.
fn cast<'m, T>(
    message: Option<&'m PrintMessage>,
    f: impl FnOnce(&'m PrintMessage) -> Option<&'m T>,
) -> &'m T {
    let Some(message) = message else {
        panic!("NullPointerException");
    };
    f(message).unwrap_or_else(|| panic!("ClassCastException"))
}

// Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/PrintTask.java:77 PrintTask.StreamedProtoPrintTask.print
// Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/PrintTask.java:81 PrintTask.StreamedProtoPrintTask.print
fn streamed_proto_print_task_print(
    out: &OutputStream,
    message: Option<&PrintMessage>,
    field_number: u32,
) -> std::io::Result<()> {
    let mut builder = analysis::ActionGraphContainer::default();
    match field_number {
        field_number::ARTIFACTS => builder.artifacts.push(
            cast(message, |m| match m {
                PrintMessage::Artifact(a) => Some(a),
                _ => None,
            })
            .clone(),
        ),
        field_number::ACTIONS => builder.actions.push(
            cast(message, |m| match m {
                PrintMessage::Action(a) => Some(a),
                _ => None,
            })
            .clone(),
        ),
        field_number::TARGETS => builder.targets.push(
            cast(message, |m| match m {
                PrintMessage::Target(a) => Some(a),
                _ => None,
            })
            .clone(),
        ),
        field_number::DEP_SET_OF_FILES => builder.dep_set_of_files.push(
            cast(message, |m| match m {
                PrintMessage::DepSetOfFiles(a) => Some(a),
                _ => None,
            })
            .clone(),
        ),
        field_number::CONFIGURATION => builder.configuration.push(
            cast(message, |m| match m {
                PrintMessage::Configuration(a) => Some(a),
                _ => None,
            })
            .clone(),
        ),
        field_number::ASPECT_DESCRIPTORS => builder.aspect_descriptors.push(
            cast(message, |m| match m {
                PrintMessage::AspectDescriptor(a) => Some(a),
                _ => None,
            })
            .clone(),
        ),
        field_number::RULE_CLASSES => builder.rule_classes.push(
            cast(message, |m| match m {
                PrintMessage::RuleClass(a) => Some(a),
                _ => None,
            })
            .clone(),
        ),
        field_number::PATH_FRAGMENTS => builder.path_fragments.push(
            cast(message, |m| match m {
                PrintMessage::PathFragment(a) => Some(a),
                _ => None,
            })
            .clone(),
        ),
        _ => panic!(
            "IllegalStateException: Unknown ActionGraphContainer field number {field_number}"
        ),
    }
    // builder.build().writeDelimitedTo(out)
    let mut bytes = Vec::new();
    builder.write_delimited_to(&mut bytes);
    out.lock().write_all(&bytes)
}

// Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/PrintTask.java:129 PrintTask.TextProtoPrintTask.print
// Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/PrintTask.java:133 PrintTask.TextProtoPrintTask.print
fn text_proto_print_task_print(
    print_stream: &OutputStream,
    message: Option<&PrintMessage>,
    message_label: &str,
) {
    // String concatenation prints a null message as "null".
    let text = match message {
        Some(message) => message.to_text(),
        None => "null".to_owned(),
    };
    let text = format!("{message_label} {{\n{text}}}\n");
    // PrintStream(out): the default charset (ISO-8859-1 on Bazel's server); a PrintStream
    // swallows the IOException of its stream.
    let _ = print_stream.lock().write_all(&latin1_encode_lossy(&text));
}

/// `CodedOutputStream.newInstance(out, OUTPUT_BUFFER_SIZE)`: bytes not yet written to the
/// stream.
struct CodedOutputStream {
    out: OutputStream,
    buffer: parking_lot::Mutex<Vec<u8>>,
}

// Java: com/google/devtools/build/lib/query2/aquery/ActionGraphProtoOutputFormatterCallback.java:61 ActionGraphProtoOutputFormatterCallback.OUTPUT_BUFFER_SIZE
const OUTPUT_BUFFER_SIZE: usize = 16384;

impl CodedOutputStream {
    /// `writeMessage`: into the buffer, which goes to the stream once it holds
    /// `OUTPUT_BUFFER_SIZE` bytes.
    fn write_message(&self, field_number: u32, message: &PrintMessage) -> std::io::Result<()> {
        let mut buffer = self.buffer.lock();
        message.write_message(field_number, &mut buffer);
        if buffer.len() >= OUTPUT_BUFFER_SIZE {
            let bytes = std::mem::take(&mut *buffer);
            drop(buffer);
            self.out.lock().write_all(&bytes)?;
        }
        Ok(())
    }

    /// `flush()`: the buffered bytes, if any, written to the stream, which is not flushed
    /// (protobuf's stream encoder, `OutputStreamEncoder.flush`).
    fn flush(&self) -> std::io::Result<()> {
        let bytes = std::mem::take(&mut *self.buffer.lock());
        if bytes.is_empty() {
            return Ok(());
        }
        self.out.lock().write_all(&bytes)
    }
}

/// Manages the various streamed output channels of aquery. This does not support JSON format.
///
/// The `output*` methods put a task in a bounded queue; one consumer (`start_consumer`, run on a
/// pool by `processOutputInParallel` or `dumpSkyframeStateInParallel`) prints the tasks in queue
/// order until `stop_consumer` puts the poison pill. The class belongs to
/// `skyframe/actiongraph/v2` (blaze_actions); it is ported next to its users.
// Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/StreamedConsumingOutputHandler.java:43 StreamedConsumingOutputHandler
pub struct StreamedConsumingOutputHandler {
    /// PORT: shared with the consumer task, which outlives a borrow.
    state: Arc<ConsumerState>,
}

struct ConsumerState {
    output_type: OutputType,
    output_stream: OutputStream,
    /// PORT: Java's caller passes a `CodedOutputStream` and the callback's `PrintStream`, both
    /// over `output_stream` (ActionGraphProtoOutputFormatterCallback.java:89-95); here the handler
    /// makes the first, and prints to `output_stream` for the second.
    coded_output_stream: CodedOutputStream,
    exit_lock: Arc<Monitor<()>>,
    /// Java's `volatile boolean`.
    ready_to_exit: AtomicBool,
    queue: Box<dyn BlockingQueue<PrintTask>>,
}

impl StreamedConsumingOutputHandler {
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/StreamedConsumingOutputHandler.java:55 StreamedConsumingOutputHandler.<init>
    pub fn new(
        output_type: OutputType,
        output_stream: OutputStream,
        queue: Box<dyn BlockingQueue<PrintTask>>,
    ) -> Self {
        blaze_util::check_argument!(
            matches!(
                output_type,
                OutputType::BINARY | OutputType::DELIMITED_BINARY | OutputType::TEXT
            ),
            "Only proto, streamed_proto and textproto outputs should be streamed."
        );
        StreamedConsumingOutputHandler {
            state: Arc::new(ConsumerState {
                output_type,
                coded_output_stream: CodedOutputStream {
                    out: output_stream.clone(),
                    buffer: parking_lot::Mutex::new(Vec::new()),
                },
                output_stream,
                exit_lock: Monitor::new(()),
                ready_to_exit: AtomicBool::new(false),
                queue,
            }),
        }
    }

    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/StreamedConsumingOutputHandler.java:113 StreamedConsumingOutputHandler.startConsumer
    pub fn start_consumer(&self) -> Callable<Result<(), TaskException>> {
        let consumer = AqueryOutputTaskConsumer {
            state: self.state.clone(),
        };
        Box::new(move || consumer.call())
    }

    /// PORT: as in Java, this waits forever if the consumer has ended with an exception while
    /// the queue is full (the put), or ends after this thread found `ready_to_exit` false and
    /// began to wait (the consumer's `finally` sets it without a notify)
    /// (StreamedConsumingOutputHandler.java:122-128, :209-212).
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/StreamedConsumingOutputHandler.java:118 StreamedConsumingOutputHandler.stopConsumer
    pub fn stop_consumer(
        &self,
        discard_remaining_tasks: bool,
    ) -> Result<(), blaze_util::thread_interrupt::InterruptedException> {
        let state = &*self.state;
        if discard_remaining_tasks {
            state.queue.drain_to(&mut Vec::new());
        }
        // This lock ensures that the method actually waits until the consumer properly exits,
        // which prevents a race condition with the #close() method below.
        let mut guard = state.exit_lock.lock();
        state.queue.put(PrintTask::poison_pill())?;
        state.exit_lock.wait_while_interruptibly(
            &mut guard,
            |_| !state.ready_to_exit.load(Ordering::SeqCst),
            None,
        )?;
        Ok(())
    }

    /// Construct the printing task and put it in the queue.
    ///
    /// PORT: as in Java, a caller that found `ready_to_exit` false just before the consumer
    /// ended with an exception waits in `put` forever once the queue is full
    /// (StreamedConsumingOutputHandler.java:135-157).
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/StreamedConsumingOutputHandler.java:133 StreamedConsumingOutputHandler.addTaskToQueue
    // PORT: skipped (rust-idiom): the task is an enum value built in add_task_to_queue: PrintTask.ProtoPrintTask.create
    // PORT: skipped (rust-idiom): the task is an enum value built in add_task_to_queue: PrintTask.StreamedProtoPrintTask.create
    // PORT: skipped (rust-idiom): the task is an enum value built in add_task_to_queue: PrintTask.TextProtoPrintTask.create
    fn add_task_to_queue(
        &self,
        message: PrintMessage,
        field_number: u32,
        message_label: &'static str,
    ) {
        let state = &*self.state;
        // This means that there was an exception in the consumer.
        if state.ready_to_exit.load(Ordering::SeqCst) {
            return;
        }
        let task = match state.output_type {
            OutputType::BINARY => PrintTask::Proto {
                message: Some(message),
                field_number,
            },
            OutputType::DELIMITED_BINARY => PrintTask::StreamedProto {
                message: Some(message),
                field_number,
            },
            OutputType::TEXT => PrintTask::TextProto {
                message: Some(message),
                message_label,
            },
            OutputType::JSON => panic!("IllegalStateException: Unknown outputType: JSON"),
        };
        if state.queue.put(task).is_err() {
            ThreadInterrupt::current().interrupt();
        }
    }

    /// `readyToExit`, for tests that order a task after the consumer's end.
    #[cfg(test)]
    fn ready_to_exit_for_testing(&self) -> bool {
        self.state.ready_to_exit.load(Ordering::SeqCst)
    }
}

/// Only runs on 1 single thread.
// Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/StreamedConsumingOutputHandler.java:177 StreamedConsumingOutputHandler.AqueryOutputTaskConsumer
// PORT: skipped (rust-idiom): the consumer is a struct literal in start_consumer: StreamedConsumingOutputHandler.AqueryOutputTaskConsumer.<init>
struct AqueryOutputTaskConsumer {
    state: Arc<ConsumerState>,
}

/// The consumer's `finally { readyToExit = true; }`.
struct SetReadyToExit<'a>(&'a AtomicBool);

impl Drop for SetReadyToExit<'_> {
    fn drop(&mut self) {
        // In case of an exception.
        self.0.store(true, Ordering::SeqCst);
    }
}

impl AqueryOutputTaskConsumer {
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/StreamedConsumingOutputHandler.java:185 StreamedConsumingOutputHandler.AqueryOutputTaskConsumer.call
    fn call(&self) -> Result<(), TaskException> {
        let state = &*self.state;
        let _finally = SetReadyToExit(&state.ready_to_exit);
        loop {
            let next_task = state.queue.take().map_err(|_| TaskException::Interrupted)?;

            if next_task == PrintTask::poison_pill() {
                let _guard = state.exit_lock.lock();
                state.ready_to_exit.store(true, Ordering::SeqCst);
                // exitLock.notify(): the monitor has no one-waiter signal; its signal_all wakes
                // every waiter, each of which rechecks its condition, and the only waiter is
                // stop_consumer's.
                state.exit_lock.signal_all();
                return Ok(());
            }
            let io = |r: std::io::Result<()>| r.map_err(|e| TaskException::Io(Arc::new(e)));
            match state.output_type {
                OutputType::BINARY => {
                    let PrintTask::Proto {
                        message,
                        field_number,
                    } = &next_task
                    else {
                        panic!("ClassCastException");
                    };
                    io(proto_print_task_print(
                        &state.coded_output_stream,
                        message.as_ref(),
                        *field_number,
                    ))?;
                }
                OutputType::DELIMITED_BINARY => {
                    let PrintTask::StreamedProto {
                        message,
                        field_number,
                    } = &next_task
                    else {
                        panic!("ClassCastException");
                    };
                    io(streamed_proto_print_task_print(
                        &state.output_stream,
                        message.as_ref(),
                        *field_number,
                    ))?;
                }
                OutputType::TEXT => {
                    let PrintTask::TextProto {
                        message,
                        message_label,
                    } = &next_task
                    else {
                        panic!("ClassCastException");
                    };
                    text_proto_print_task_print(
                        &state.output_stream,
                        message.as_ref(),
                        message_label,
                    );
                }
                OutputType::JSON => panic!(
                    "IllegalStateException: Unknown outputType {}",
                    state.output_type.format_name()
                ),
            }
        }
    }
}

impl AqueryOutputHandler for StreamedConsumingOutputHandler {
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/StreamedConsumingOutputHandler.java:72 StreamedConsumingOutputHandler.outputArtifact
    fn output_artifact(&self, message: analysis::Artifact) {
        self.add_task_to_queue(
            PrintMessage::Artifact(message),
            field_number::ARTIFACTS,
            "artifacts",
        );
    }
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/StreamedConsumingOutputHandler.java:77 StreamedConsumingOutputHandler.outputAction
    fn output_action(&self, message: analysis::Action) {
        self.add_task_to_queue(
            PrintMessage::Action(message),
            field_number::ACTIONS,
            "actions",
        );
    }
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/StreamedConsumingOutputHandler.java:82 StreamedConsumingOutputHandler.outputTarget
    fn output_target(&self, message: analysis::Target) {
        self.add_task_to_queue(
            PrintMessage::Target(message),
            field_number::TARGETS,
            "targets",
        );
    }
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/StreamedConsumingOutputHandler.java:87 StreamedConsumingOutputHandler.outputDepSetOfFiles
    fn output_dep_set_of_files(&self, message: analysis::DepSetOfFiles) {
        self.add_task_to_queue(
            PrintMessage::DepSetOfFiles(message),
            field_number::DEP_SET_OF_FILES,
            "dep_set_of_files",
        );
    }
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/StreamedConsumingOutputHandler.java:92 StreamedConsumingOutputHandler.outputConfiguration
    fn output_configuration(&self, message: analysis::Configuration) {
        self.add_task_to_queue(
            PrintMessage::Configuration(message),
            field_number::CONFIGURATION,
            "configuration",
        );
    }
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/StreamedConsumingOutputHandler.java:97 StreamedConsumingOutputHandler.outputAspectDescriptor
    fn output_aspect_descriptor(&self, message: analysis::AspectDescriptor) {
        self.add_task_to_queue(
            PrintMessage::AspectDescriptor(message),
            field_number::ASPECT_DESCRIPTORS,
            "aspect_descriptors",
        );
    }
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/StreamedConsumingOutputHandler.java:103 StreamedConsumingOutputHandler.outputRuleClass
    fn output_rule_class(&self, message: analysis::RuleClass) {
        self.add_task_to_queue(
            PrintMessage::RuleClass(message),
            field_number::RULE_CLASSES,
            "rule_classes",
        );
    }
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/StreamedConsumingOutputHandler.java:108 StreamedConsumingOutputHandler.outputPathFragment
    fn output_path_fragment(&self, message: analysis::PathFragment) {
        self.add_task_to_queue(
            PrintMessage::PathFragment(message),
            field_number::PATH_FRAGMENTS,
            "path_fragments",
        );
    }

    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/StreamedConsumingOutputHandler.java:160 StreamedConsumingOutputHandler.close
    fn close(&self) -> std::io::Result<()> {
        let state = &*self.state;
        match state.output_type {
            OutputType::BINARY => state.coded_output_stream.flush(),
            OutputType::DELIMITED_BINARY => state.output_stream.lock().flush(),
            OutputType::TEXT => {
                // printStream.flush(): a PrintStream swallows the IOException of its stream.
                let _ = state.output_stream.lock().flush();
                Ok(())
            }
            OutputType::JSON => panic!("IllegalStateException: Unknown outputType: JSON"),
        }
    }
}

impl NamedThreadSafeOutputFormatterCallback<KeyedConfiguredTargetValue>
    for ActionGraphProtoOutputFormatterCallback<'_>
{
    // Java: com/google/devtools/build/lib/query2/aquery/ActionGraphProtoOutputFormatterCallback.java:101 ActionGraphProtoOutputFormatterCallback.getName
    fn get_name(&self) -> String {
        self.output_type.format_name().to_owned()
    }
}

impl ThreadSafeOutputFormatterCallback<KeyedConfiguredTargetValue>
    for ActionGraphProtoOutputFormatterCallback<'_>
{
}

impl Callback<KeyedConfiguredTargetValue> for ActionGraphProtoOutputFormatterCallback<'_> {
    fn process(&self, partial_result: &[KeyedConfiguredTargetValue]) -> Result<(), QueryError> {
        output_formatter_callback_process(self, partial_result)
    }
}

impl OutputFormatterCallback<KeyedConfiguredTargetValue>
    for ActionGraphProtoOutputFormatterCallback<'_>
{
    // Java: com/google/devtools/build/lib/query2/aquery/ActionGraphProtoOutputFormatterCallback.java:106 ActionGraphProtoOutputFormatterCallback.close
    fn close(&self, fail_fast: bool) -> Result<(), OutputFormatterError> {
        if !fail_fast {
            // The profiler block of ActionGraphProtoOutputFormatterCallback.java:108.
            let _c = Profiler::instance().profile(ProfilerTask::INFO, "aqueryOutputHandler.close");
            if let Some(handler) = &self.aquery_output_handler {
                handler.close()?;
            }
        }
        Ok(())
    }

    // Java: com/google/devtools/build/lib/query2/aquery/ActionGraphProtoOutputFormatterCallback.java:115 ActionGraphProtoOutputFormatterCallback.processOutput
    fn process_output(
        &self,
        partial_result: &[KeyedConfiguredTargetValue],
    ) -> Result<(), OutputFormatterError> {
        // PORT: Java builds the ActionGraphDump in the constructor; it is built here, on the
        // handler made there. PostAnalysisQueryProcessor calls processOutput exactly once, so the
        // dump's id caches span the whole output as in Java.
        blaze_util::check_state!(
            !self.processed.swap(true, Ordering::SeqCst),
            "processOutput called more than once"
        );
        let Some(handler) = &self.aquery_output_handler else {
            return Ok(());
        };
        let options = self.options;
        let action_filters: Arc<dyn AqueryActionFilterTrait + Send + Sync> =
            self.action_filters.clone();
        let action_graph_dump = Arc::new(ActionGraphDump::new(
            options.include_commandline,
            options.include_artifacts,
            options.include_pruned_inputs,
            Some(action_filters),
            options.include_param_files,
            options.include_file_write_contents,
            handler.as_output_handler(),
        ));
        if let Some(aquery_consuming_output_handler) = handler.as_consuming() {
            return self.process_output_in_parallel(
                aquery_consuming_output_handler,
                &action_graph_dump,
                partial_result,
            );
        }

        // The profiler block of ActionGraphProtoOutputFormatterCallback.java:121.
        let _c = Profiler::instance().profile(ProfilerTask::INFO, "process partial result");
        // Enabling includeParamFiles should enable includeCommandline by default.
        // PORT: skipped (no reader after this write in the command: the dump took the value in its constructor (ActionGraphProtoOutputFormatterCallback.java:76), AqueryProcessor.java:95 reads it before, and the text and summary callbacks, its other readers, are not used in the same command): options.includeCommandline |= options.includeParamFiles (ActionGraphProtoOutputFormatterCallback.java:124)
        let graph = self.accessor.get_graph();
        for configured_target_value in partial_result {
            match process_single_entry(
                &action_graph_dump,
                options.use_aspects,
                &**graph,
                configured_target_value,
            ) {
                Ok(()) => {}
                Err(ActionGraphDumpError::Interrupted) => return Err(interrupted()),
                Err(ActionGraphDumpError::Io(e)) => return Err(e.into()),
                // CommandLineExpansionException | TemplateExpansionException
                Err(e) => return Err(std::io::Error::other(e.to_string()).into()),
            }
        }
        Ok(())
    }

    fn io_exception_slot(&self) -> &IoExceptionSlot {
        &self.io_exception
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::time::{Duration, Instant};

    /// A stream whose every write and flush fails.
    struct FailingSink;

    impl Write for FailingSink {
        fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("sink refuses the write"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::Error::other("sink refuses the flush"))
        }
    }

    /// A stream that keeps what is written and whose flush fails.
    struct UnflushableSink(Arc<parking_lot::Mutex<Vec<u8>>>);

    impl Write for UnflushableSink {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::Error::other("sink refuses the flush"))
        }
    }

    fn handler(output_type: OutputType, out: OutputStream) -> Arc<StreamedConsumingOutputHandler> {
        handler_with_capacity(output_type, out, 64)
    }

    fn handler_with_capacity(
        output_type: OutputType,
        out: OutputStream,
        capacity: usize,
    ) -> Arc<StreamedConsumingOutputHandler> {
        Arc::new(StreamedConsumingOutputHandler::new(
            output_type,
            out,
            Box::new(LinkedBlockingQueue::with_capacity(capacity)),
        ))
    }

    fn vec_sink() -> (Arc<parking_lot::Mutex<Vec<u8>>>, OutputStream) {
        let sink = Arc::new(parking_lot::Mutex::new(Vec::<u8>::new()));
        let out: OutputStream = sink.clone();
        (sink, out)
    }

    fn artifact(id: u32) -> analysis::Artifact {
        analysis::Artifact {
            id,
            ..Default::default()
        }
    }

    fn task(
        f: impl FnOnce() -> Result<(), TaskException> + Send + 'static,
    ) -> Callable<Result<(), TaskException>> {
        Box::new(f)
    }

    /// The tasks on a pool of four slots.
    fn run(
        h: &StreamedConsumingOutputHandler,
        tasks: Vec<Callable<Result<(), TaskException>>>,
    ) -> Result<(), OutputFormatterError> {
        process_tasks_in_parallel(h, 4, || tasks)
    }

    /// Waits (at most a minute) until the consumer has ended.
    fn await_consumer_end(h: &StreamedConsumingOutputHandler) {
        let deadline = Instant::now() + Duration::from_secs(60);
        while !h.ready_to_exit_for_testing() {
            assert!(Instant::now() < deadline, "the consumer did not end");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    // Not oracle-checked: the server's output reaches the client through gRPC, so no oracle run
    // gives a sink that fails at the server. The expected text is the sink's own: the consumer's
    // IOException is the root cause, thrown as itself by `throwIfInstanceOf(cause,
    // IOException.class)` (ActionGraphProtoOutputFormatterCallback.java:180).
    #[test]
    fn blaze_only_streamed_proto_failing_sink_reports_the_sink_io_exception() {
        let out: OutputStream = Arc::new(parking_lot::Mutex::new(FailingSink));
        let h = handler(OutputType::DELIMITED_BINARY, out);
        let producer = h.clone();
        let result = run(
            &h,
            vec![task(move || {
                producer.output_artifact(artifact(1));
                // The consumer ends with the sink's exception before the task returns, so the
                // stop that follows finds readyToExit set (see stop_consumer's note).
                await_consumer_end(&producer);
                // Ignored: the consumer has ended.
                producer.output_artifact(artifact(2));
                Ok(())
            })],
        );
        match result {
            Err(OutputFormatterError::Io(e)) => assert_eq!(e.to_string(), "sink refuses the write"),
            other => panic!("expected the sink's IOException, got {other:?}"),
        }
    }

    // Not oracle-checked: the bytes are written from Java's StreamedProtoPrintTask.print
    // (PrintTask.java:81-113): each message in an ActionGraphContainer of its own, written by
    // writeDelimitedTo: the container's length (4) as a varint, the tag of the container's field
    // 1 (`artifacts`, analysis_v2.proto:26) with wire type 2 (0x0a), the artifact's length (2),
    // then the artifact's field 1 (`id`, analysis_v2.proto:41) as a varint (0x08, id).
    #[test]
    fn blaze_only_streamed_proto_prints_each_message_in_one_container() {
        let (sink, out) = vec_sink();
        let h = handler(OutputType::DELIMITED_BINARY, out);
        let producer = h.clone();
        run(
            &h,
            vec![task(move || {
                producer.output_artifact(artifact(1));
                producer.output_artifact(artifact(2));
                Ok(())
            })],
        )
        .unwrap();
        h.close().unwrap();
        // One task: its messages in the order they were put.
        assert_eq!(
            *sink.lock(),
            vec![0x04, 0x0a, 0x02, 0x08, 0x01, 0x04, 0x0a, 0x02, 0x08, 0x02]
        );
    }

    // Not oracle-checked: the bytes are written from Java's `CodedOutputStream.writeMessage(1,
    // artifact)` (PrintTask.java:61): the tag of field 1 with wire type 2 (0x0a), the length,
    // then the artifact's field 1 as a varint (0x08, id). They stay in the 16384-byte buffer
    // until close, and close writes them without flushing the stream
    // (StreamedConsumingOutputHandler.java:163, protobuf's OutputStreamEncoder.flush).
    #[test]
    fn blaze_only_proto_close_writes_the_buffer_and_does_not_flush_the_stream() {
        let sink = Arc::new(parking_lot::Mutex::new(Vec::<u8>::new()));
        let out: OutputStream = Arc::new(parking_lot::Mutex::new(UnflushableSink(sink.clone())));
        let h = handler(OutputType::BINARY, out);
        let producer = h.clone();
        run(
            &h,
            vec![task(move || {
                producer.output_artifact(artifact(1));
                producer.output_artifact(artifact(2));
                Ok(())
            })],
        )
        .unwrap();
        assert!(
            sink.lock().is_empty(),
            "the bytes stay in the buffer until close"
        );
        h.close().unwrap();
        assert_eq!(
            *sink.lock(),
            vec![0x0a, 0x02, 0x08, 0x01, 0x0a, 0x02, 0x08, 0x02]
        );
    }

    // Oracle-checked: the expected text is lines 67-75 of the oracle record
    // ~/.cache/blaze/work/query-6/tp-oracle/textproto.txt (sha256
    // 5ed1a8f45969d5284f3d3f36318b1d8d60d9a4c617f5e88c2e37780f481a216b; `aquery
    // --output=textproto //dp:b` on a genrule, Bazel 9.3.2): the path fragment of `b.txt` and its
    // output artifact, put in that order by one task.
    #[test]
    fn blaze_only_text_proto_prints_label_and_message() {
        let (sink, out) = vec_sink();
        let h = handler(OutputType::TEXT, out);
        let producer = h.clone();
        run(
            &h,
            vec![task(move || {
                producer.output_path_fragment(analysis::PathFragment {
                    id: 6,
                    label: "b.txt".to_owned(),
                    parent_id: 7,
                });
                producer.output_artifact(analysis::Artifact {
                    id: 2,
                    path_fragment_id: 6,
                    ..Default::default()
                });
                Ok(())
            })],
        )
        .unwrap();
        h.close().unwrap();
        assert_eq!(
            String::from_utf8(sink.lock().clone()).unwrap(),
            "path_fragments {\nid: 6\nlabel: \"b.txt\"\nparent_id: 7\n}\n\
             artifacts {\nid: 2\npath_fragment_id: 6\n}\n"
        );
    }

    #[test]
    fn blaze_only_a_task_command_line_expansion_exception_becomes_an_io_exception() {
        let (_sink, out) = vec_sink();
        let h = handler(OutputType::TEXT, out);
        let result = run(
            &h,
            vec![task(|| {
                Err(TaskException::CommandLineExpansion(
                    "bad command line".to_owned(),
                ))
            })],
        );
        match result {
            Err(OutputFormatterError::Io(e)) => assert_eq!(e.to_string(), "bad command line"),
            other => panic!("expected an IOException, got {other:?}"),
        }
    }

    #[test]
    fn blaze_only_a_task_io_exception_is_thrown_as_itself() {
        let (_sink, out) = vec_sink();
        let h = handler(OutputType::TEXT, out);
        let e = Arc::new(std::io::Error::other("template unreadable"));
        let thrown = e.clone();
        match run(&h, vec![task(move || Err(TaskException::Io(thrown)))]) {
            Err(OutputFormatterError::Io(io)) => assert!(Arc::ptr_eq(&io, &e)),
            other => panic!("expected the task's IOException, got {other:?}"),
        }
    }

    #[test]
    fn blaze_only_a_task_interrupted_exception_is_thrown() {
        let (_sink, out) = vec_sink();
        let h = handler(OutputType::TEXT, out);
        assert!(matches!(
            run(&h, vec![task(|| Err(TaskException::Interrupted))]),
            Err(OutputFormatterError::Interrupted(_))
        ));
    }

    #[test]
    fn blaze_only_a_task_unchecked_exception_is_thrown_as_itself() {
        let (_sink, out) = vec_sink();
        let h = handler(OutputType::BINARY, out);
        let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = run(&h, vec![task(|| panic!("task failed"))]);
        }))
        .expect_err("the task's exception is thrown again");
        assert_eq!(
            Throwable::from_panic(payload).message(),
            "task failed".to_owned()
        );
    }

    // Not oracle-checked: no oracle record of a failing `map_each` substitution was made. The
    // text is Java's (ActionGraphProtoOutputFormatterCallback.java:183): the root cause of a
    // TemplateExpansionException is its EvalException, which no catch clause names.
    #[test]
    #[should_panic(expected = "IllegalStateException: Unexpected exception type: ")]
    fn blaze_only_a_task_template_expansion_exception_is_unexpected() {
        let (_sink, out) = vec_sink();
        let h = handler(OutputType::TEXT, out);
        let _ = run(
            &h,
            vec![task(|| {
                Err(TaskException::TemplateExpansion(
                    "map_each failed".to_owned(),
                ))
            })],
        );
    }

    // Not oracle-checked: no oracle route gives a cancelled task here (only invokeAll cancels,
    // and then it throws InterruptedException before any get). The text is the class name a
    // CancellationException prints, thrown by throwIfUnchecked
    // (ActionGraphProtoOutputFormatterCallback.java:182).
    #[test]
    #[should_panic(expected = "java.util.concurrent.CancellationException")]
    fn blaze_only_map_execution_failure_cancellation_is_thrown_as_itself() {
        map_execution_failure(ExecutionFailure::Unchecked(ExecutionCause::Cancellation));
    }

    #[test]
    fn blaze_only_an_interrupt_of_the_waiting_thread_leaves_with_interrupted_exception() {
        let (_sink, out) = vec_sink();
        let h = handler(OutputType::TEXT, out);
        let me = ThreadInterrupt::current();
        let interrupter = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            me.interrupt();
        });
        // The task waits until invokeAll cancels it with an interrupt of its runner; the
        // consumer is left waiting in take (see run_tasks_with_consumer's note).
        let result = run(
            &h,
            vec![task(|| {
                blaze_util::concurrent::interruptible_wait::sleep(Duration::from_secs(600))
                    .map_err(|_| TaskException::Interrupted)
            })],
        );
        interrupter.join().unwrap();
        assert!(matches!(result, Err(OutputFormatterError::Interrupted(_))));
    }

    /// `f` on another thread; panics if it has not returned within two minutes.
    fn within_two_minutes<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = send.send(f());
        });
        receive
            .recv_timeout(Duration::from_secs(120))
            .expect("the output did not finish: the pool hangs")
    }

    // Review F1: with one slot the consumer holds the only worker while it waits in take; Java's
    // queue wait goes through the pool's managed block, which starts a spare worker for the
    // tasks.
    #[test]
    fn blaze_only_one_slot_pool_prints_the_output() {
        let (sink, out) = vec_sink();
        let h = handler(OutputType::TEXT, out);
        let producer = h.clone();
        let consumer_side = h.clone();
        within_two_minutes(move || {
            process_tasks_in_parallel(&consumer_side, 1, || {
                vec![task(move || {
                    producer.output_artifact(artifact(1));
                    Ok(())
                })]
            })
        })
        .unwrap();
        h.close().unwrap();
        // Not oracle-checked: the text is written from the Java, PrintTask.java:134 with the
        // artifact in protobuf's text format.
        assert_eq!(
            String::from_utf8(sink.lock().clone()).unwrap(),
            "artifacts {\nid: 1\n}\n"
        );
    }

    // Review N1: the product's queue at one processor holds two tasks
    // (ActionGraphProtoOutputFormatterCallback.java:51), and one action gives more messages
    // than that, so the task waits in put and the consumer in take, in turn, on one slot.
    // Not oracle-checked: the bytes are written from Java's ProtoPrintTask.print
    // (PrintTask.java:59-61), as in blaze_only_proto_close_writes_the_buffer_and_does_not_flush_the_stream.
    #[test]
    fn blaze_only_one_slot_pool_with_a_full_queue_prints_every_message_in_order() {
        let (sink, out) = vec_sink();
        let h = handler_with_capacity(OutputType::BINARY, out, 2);
        let producer = h.clone();
        let consumer_side = h.clone();
        within_two_minutes(move || {
            process_tasks_in_parallel(&consumer_side, 1, || {
                vec![task(move || {
                    for id in 1..=10 {
                        producer.output_artifact(artifact(id));
                    }
                    Ok(())
                })]
            })
        })
        .unwrap();
        h.close().unwrap();
        let expected: Vec<u8> = (1..=10u8).flat_map(|id| [0x0a, 0x02, 0x08, id]).collect();
        assert_eq!(*sink.lock(), expected);
    }
}
