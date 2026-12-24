//! Port of `com/google/devtools/build/lib/runtime/ExecutionGraphModule.java`: the module that
//! writes a partial execution graph with performance data
//! (`--experimental_enable_execution_graph_log`).
//!
//! The module registers a subscriber on the command's event bus ([`ExecutionGraphSubscriber`])
//! and creates its [`ActionDumpWriter`] when the execution phase starts. The `BuildCompleteEvent`
//! reaches it through [`build_complete`], called by the build command where Java's subscribers
//! run; the log it publishes joins the build tool logs after `BuildSummaryStatsModule`'s.

use std::collections::{BTreeSet, HashMap};
use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, Ordering};
use std::sync::{Arc, Weak, mpsc};
use std::time::Instant;

use blaze_actions::Artifact;
use blaze_buildtool::buildtool::build_result::BuildToolLogCollection;
use blaze_exec::actions::spawn_metrics::SpawnMetrics;
use blaze_exec::actions::{ActionInputRef, InputMetadataProvider};
use blaze_optdefs::command::execution_graph_module::{
    DependencyInfo, ExecutionGraphModuleExecutionGraphOptions,
};
use blaze_protos::JavaMessage;
use blaze_protos::execution_graph::{Metrics, Node, metrics::RetryMillisByErrorEntry};
use blaze_protos::failure_details::{self, FailureDetail, failure_detail::Category};
use blaze_vfs::Path;
use parking_lot::Mutex;

use crate::command_environment::{BlazeModuleEnvironment, CommandEnvironment};
use crate::module::AbruptExitException;
use blaze_util::thread_interrupt::{self, InterruptedException};

/// `ACTION_DUMP_NAME`.
pub const ACTION_DUMP_NAME: &str = "execution_graph_dump.proto.zst";

/// What a `NodeInfo` records about a node: its index and when it finished.
// Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:669 ActionDumpWriter.NodeInfo
#[derive(Clone, Copy, Debug)]
struct NodeInfo {
    index: i32,
    finish_ms: i64,
}

/// A spawn as `ActionDumpWriter.toProto(SpawnExecutedEvent)` reads it.
pub struct SpawnNode<'a> {
    /// `event.getActionMetadata().prettyPrint()`.
    pub description: &'a str,
    /// `spawn.getMnemonic()`.
    pub mnemonic: &'a str,
    /// `spawnResult.getRunnerName()`, `getRunnerSubtype()`.
    pub runner: &'a str,
    pub runner_subtype: &'a str,
    /// `event.getSpawnIdentifier()`.
    pub identifier: Option<&'a str>,
    /// `spawn.getResourceOwner().getOwner()`: `getLabel().toString()`, `getTargetKind()`.
    pub owner_label: Option<String>,
    pub owner_target_kind: Option<&'a str>,
    /// `spawnResult.getMetrics()`.
    pub metrics: &'a SpawnMetrics,
    /// `event.getStartTimeInstant().toEpochMilli()`.
    pub start_millis: i64,
    /// `spawn.getResourceOwner().getPrimaryOutput()`.
    pub resource_owner_primary_output: Option<ActionInputRef>,
    /// `spawn.getOutputFiles()`.
    pub output_files: &'a [ActionInputRef],
    /// `spawn.getOutputEdgesForExecutionGraph()`: the output files (no Bazel 9 spawn overrides
    /// it but `SpawnIncludeScanner`'s, which Bazel does not use).
    pub output_edges: &'a [ActionInputRef],
    /// The inputs whose producers are the node's dependencies: `spawn.getInputFiles()`.
    ///
    /// PORT: Java takes the resource owner's inputs when it is an `AbstractFileWriteAction` and
    /// `--experimental_execution_graph_enable_edges_from_filewrite_actions` is set; in Bazel 9
    /// no spawn has such an owner (`FileWriteStrategy`, the only `FileWriteActionContext`,
    /// writes the file without a spawn), so the spawn's inputs are the ones Java takes.
    pub input_files: Vec<ActionInputRef>,
    /// `event.getInputMetadataProvider()`.
    pub input_metadata_provider: Option<&'a dyn InputMetadataProvider>,
}

/// An action as `ActionDumpWriter.actionToNode` reads it.
pub struct ActionNode<'a> {
    /// `action.prettyPrint()`, `getMnemonic()`.
    pub description: String,
    pub mnemonic: String,
    /// `action.getOwner()`: `getLabel().toString()`, `getTargetKind()`.
    pub owner_label: Option<String>,
    pub owner_target_kind: Option<String>,
    /// `action.getOutputs()`, `getPrimaryOutput()`, `getInputs()`.
    pub outputs: Vec<ActionInputRef>,
    pub primary_output: Option<ActionInputRef>,
    pub inputs: Vec<ActionInputRef>,
    pub input_metadata_provider: Option<&'a dyn InputMetadataProvider>,
}

/// Where the writer's bytes go and how the log is published.
// PORT: skipped (rust-idiom): the subclass is the Filesystem destination of the one writer: ExecutionGraphModule.FilesystemActionDumpWriter.<init>
// PORT: skipped (rust-idiom): the subclass is the Streaming destination of the one writer: ExecutionGraphModule.StreamingActionDumpWriter.<init>
enum DumpDestination {
    /// `FilesystemActionDumpWriter`: a file listed as a local build tool log.
    Filesystem(Path),
    /// `StreamingActionDumpWriter` with the uploader's `EMPTY_UPLOAD`: a null stream whose URI
    /// future failed (see `profiler_init::BuildEventArtifactInstrumentationOutput`).
    Streaming,
    /// A test's buffer (`setWriter`): nothing is published.
    #[allow(dead_code)]
    Test,
}

enum QueueEntry {
    Data(Vec<u8>),
    /// `INVOCATION_COMPLETED`.
    InvocationCompleted,
}

enum Queue {
    Unbounded(mpsc::Sender<QueueEntry>),
    Bounded(mpsc::SyncSender<QueueEntry>),
}

/// `ActionDumpWriter`: turns actions and spawns into nodes and writes them, zstd-compressed and
/// length-delimited, from its own thread ("action-graph-writer").
// Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:431 ActionDumpWriter
pub struct ActionDumpWriter {
    /// `bugReporter.sendNonFatalBugReport`, with the exception's `toString()`.
    non_fatal_bug_reporter: Arc<dyn Fn(&str) + Send + Sync>,
    /// `bugReporter.logUnexpected`, with the formatted message.
    log_unexpected: Arc<dyn Fn(&str) + Send + Sync>,
    local_lock_free_output_enabled: bool,
    #[allow(dead_code)]
    log_file_write_edges: bool,
    output_to_node: Mutex<HashMap<ActionInputRef, NodeInfo>>,
    output_to_discover_inputs_time_ms: Mutex<HashMap<ActionInputRef, i32>>,
    dep_type: DependencyInfo,
    next_index: AtomicI32,
    queue: Queue,
    blocked_millis: AtomicI64,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    destination: DumpDestination,
}

/// `ActionDumpQueueFullException`.
// Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:729 ActionDumpWriter.ActionDumpQueueFullException
fn action_dump_queue_full_exception(blocked_ms: i64) -> String {
    format!(
        "com.google.devtools.build.lib.runtime.ExecutionGraphModule$ActionDumpWriter$ActionDumpQueueFullException: \
         Action dump queue was full and put() blocked for {blocked_ms}ms."
    )
}

/// `OUTPUT_BUFFER_SIZE`: 2 MiB.
const OUTPUT_BUFFER_SIZE: usize = 1 << 21;

impl ActionDumpWriter {
    // Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:707 ActionDumpWriter.<init>
    fn new(
        local_lock_free_output_enabled: bool,
        log_file_write_edges: bool,
        out_stream: Box<dyn Write + Send>,
        dep_type: DependencyInfo,
        queue_size: i32,
        destination: DumpDestination,
    ) -> Arc<ActionDumpWriter> {
        let (queue, receiver) = if queue_size < 0 {
            let (sender, receiver) = mpsc::channel();
            (Queue::Unbounded(sender), receiver)
        } else {
            // new LinkedBlockingQueue<>(0): its constructor rejects a capacity below 1.
            if queue_size == 0 {
                panic!("java.lang.IllegalArgumentException");
            }
            let (sender, receiver) = mpsc::sync_channel(queue_size as usize);
            (Queue::Bounded(sender), receiver)
        };
        let writer = Arc::new(ActionDumpWriter {
            non_fatal_bug_reporter: Arc::new(blaze_util::bug_report::send_non_fatal_bug_report),
            log_unexpected: Arc::new(blaze_util::bug_report::log_unexpected),
            local_lock_free_output_enabled,
            log_file_write_edges,
            output_to_node: Mutex::new(HashMap::new()),
            output_to_discover_inputs_time_ms: Mutex::new(HashMap::new()),
            dep_type,
            next_index: AtomicI32::new(0),
            queue,
            blocked_millis: AtomicI64::new(0),
            thread: Mutex::new(None),
            destination,
        });
        let thread = std::thread::Builder::new()
            .name("action-graph-writer".to_owned())
            .spawn(move || run(out_stream, receiver))
            .expect("action-graph-writer thread");
        *writer.thread.lock() = Some(thread);
        writer
    }

    // Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:433 ActionDumpWriter.actionToNode
    fn action_to_node(
        &self,
        action: &ActionNode<'_>,
        start_millis: i64,
        finish_millis: i64,
    ) -> Node {
        let index = self.next_index.fetch_add(1, Ordering::SeqCst);
        let mut node = Node {
            metrics: Some(Metrics {
                start_timestamp_millis: start_millis,
                duration_millis: (finish_millis - start_millis) as i32,
                process_millis: (finish_millis - start_millis) as i32,
                ..Default::default()
            }),
            description: action.description.clone(),
            mnemonic: action.mnemonic.clone(),
            ..Default::default()
        };
        if self.dep_type != DependencyInfo::NONE {
            node.index = index;
        }
        set_fields_from_owner(
            &mut node,
            action.owner_label.as_deref(),
            action.owner_target_kind.as_deref(),
        );
        self.maybe_add_edges(
            &mut node,
            &action.outputs,
            action.primary_output.as_ref(),
            &action.inputs,
            action.input_metadata_provider,
            start_millis,
            finish_millis - start_millis,
            index,
        );
        node
    }

    // Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:477 ActionDumpWriter.toProto
    fn to_proto(&self, spawn: &SpawnNode<'_>) -> Node {
        let index = self.next_index.fetch_add(1, Ordering::SeqCst);
        let start_millis = spawn.start_millis;
        let mut node = Node {
            // TODO(vanja) consider switching prettyPrint() to description()
            description: spawn.description.to_owned(),
            mnemonic: spawn.mnemonic.to_owned(),
            runner: spawn.runner.to_owned(),
            runner_subtype: spawn.runner_subtype.to_owned(),
            ..Default::default()
        };
        if let Some(identifier) = spawn.identifier {
            node.identifier = identifier.to_owned();
        }
        if self.dep_type != DependencyInfo::NONE {
            node.index = index;
        }
        set_fields_from_owner(
            &mut node,
            spawn.owner_label.as_deref(),
            spawn.owner_target_kind,
        );

        let metrics = spawn.metrics;
        let mut total_millis = metrics.total_time_in_ms;

        let first_output = get_first_output(
            spawn.resource_owner_primary_output.as_ref(),
            spawn.output_files,
        );
        // ConcurrentHashMap.get(null) throws.
        let first_output = first_output.unwrap_or_else(|| panic!("java.lang.NullPointerException"));
        let discover_inputs_time_in_ms = {
            let mut times = self.output_to_discover_inputs_time_ms.lock();
            // Remove this so we don't count it again later, if an action has multiple spawns.
            times.remove(&first_output)
        };
        if let Some(t) = discover_inputs_time_in_ms {
            total_millis = total_millis.wrapping_add(t);
        }

        let metrics_proto = Metrics {
            start_timestamp_millis: start_millis,
            duration_millis: total_millis,
            fetch_millis: metrics.fetch_time_in_ms,
            discover_inputs_millis: discover_inputs_time_in_ms.unwrap_or(0),
            parse_millis: metrics.parse_time_in_ms,
            process_millis: metrics.execution_wall_time_in_ms,
            queue_millis: metrics.queue_time_in_ms,
            retry_millis: metrics.retry_time_in_ms(),
            setup_millis: metrics.setup_time_in_ms,
            upload_millis: metrics.upload_time_in_ms,
            network_millis: metrics.network_time_in_ms,
            other_millis: metrics.other_time_in_ms(),
            process_outputs_millis: metrics.process_outputs_time_in_ms,
            retry_millis_by_error: metrics
                .retry_time_in_ms
                .iter()
                .map(|(k, v)| RetryMillisByErrorEntry { key: *k, value: *v })
                .collect(),
        };

        // maybeAddEdges can take a while, so do it last and try to give up references to any
        // objects we won't need.
        self.maybe_add_edges(
            &mut node,
            spawn.output_edges,
            spawn.resource_owner_primary_output.as_ref(),
            &spawn.input_files,
            spawn.input_metadata_provider,
            start_millis,
            i64::from(total_millis),
            index,
        );
        node.metrics = Some(metrics_proto);
        node
    }

    // Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:567 ActionDumpWriter.maybeAddEdges
    #[allow(clippy::too_many_arguments)]
    fn maybe_add_edges(
        &self,
        node: &mut Node,
        outputs: &[ActionInputRef],
        metadata_primary_output: Option<&ActionInputRef>,
        inputs: &[ActionInputRef],
        input_metadata_provider: Option<&dyn InputMetadataProvider>,
        start_millis: i64,
        total_millis: i64,
        index: i32,
    ) {
        if self.dep_type == DependencyInfo::NONE {
            return;
        }

        if let Some(primary_output) = get_first_output(metadata_primary_output, outputs) {
            // If primaryOutput is null, then we know that outputs is also empty, and we don't
            // need to do any of the following.
            let mut output_to_node = self.output_to_node.lock();
            if let Some(previous_attempt) = output_to_node.get(&primary_output).copied() {
                // The same action may issue multiple spawns for various reasons: actions with
                // multiple spawns, remote execution splitting a spawn, test retries, Java
                // compilation fallback, a retry after a remote failure with --local_fallback
                // (sequentially), or dynamic execution with --experimental_local_lockfree_output
                // (in parallel).
                if previous_attempt.finish_ms <= start_millis {
                    node.retry_of = Some(previous_attempt.index);
                } else if self.local_lock_free_output_enabled {
                    // Special case what could be dynamic execution with
                    // `--experimental_local_lockfree_output`, skip adding the dependencies for
                    // the second spawn, but report both spawns.
                    return;
                } else {
                    // TODO(b/227635546): Remove the bug report once we capture all cases when
                    // it can fire.
                    drop(output_to_node);
                    (self.non_fatal_bug_reporter)(&format!(
                        "java.lang.IllegalStateException: See b/227635546. Multiple spawns \
                         produced '{}' with overlapping execution time. Previous index: {}. \
                         Current index: {}",
                        primary_output.0.get_exec_path_string(),
                        previous_attempt.index,
                        index
                    ));
                    output_to_node = self.output_to_node.lock();
                }
            }

            let current_attempt = NodeInfo {
                index,
                finish_ms: start_millis + total_millis,
            };
            for output in outputs {
                output_to_node.insert(output.clone(), current_attempt);
            }
            // Some actions, like tests, don't have their primary output in getOutputFiles().
            output_to_node.insert(primary_output, current_attempt);
        }

        let mut runfiles_artifacts: Vec<ActionInputRef> = Vec::new();

        // Don't store duplicate deps. This saves some storage space, and uses less memory when
        // the action dump is parsed. Using a TreeSet is not slower than a HashSet, and it seems
        // that keeping the deps ordered compresses better. See cl/377153712.
        let mut deps: BTreeSet<i32> = BTreeSet::new();

        for input in inputs {
            // We don't use inputMetadataProvider.getRunfilesTrees() because this method is called
            // both for Spawns and Actions and the runfiles on a Spawn can be a subset of the
            // runfiles of the action during whose execution it was created.
            if input.0.as_artifact().is_some_and(|a| a.is_runfiles_tree())
                && let Some(provider) = input_metadata_provider
            {
                // This is a runfiles tree. Collect the artifacts in it.
                // getRunfilesMetadata(input).getRunfilesTree().getArtifacts(): the metadata of
                // an input runfiles tree is there (Java dereferences it).
                let runfiles = provider
                    .get_runfiles_metadata(input)
                    .unwrap_or_else(|| panic!("java.lang.NullPointerException"));
                runfiles_artifacts.extend(runfiles.get_all_artifacts().cloned());
            }

            if self.dep_type == DependencyInfo::ALL {
                self.maybe_add_artifact_dependency(&mut deps, input);
            }
        }

        for runfiles_input in &runfiles_artifacts {
            self.maybe_add_artifact_dependency(&mut deps, runfiles_input);
        }

        node.dependent_index.extend(deps);
    }

    // Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:662 ActionDumpWriter.maybeAddArtifactDependency
    fn maybe_add_artifact_dependency(&self, deps: &mut BTreeSet<i32>, input: &ActionInputRef) {
        if let Some(dep) = self.output_to_node.lock().get(input) {
            deps.insert(dep.index);
        }
    }

    // Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:735 ActionDumpWriter.enqueue
    fn enqueue_bytes(&self, entry: QueueEntry) {
        match &self.queue {
            Queue::Unbounded(sender) => {
                // The writer thread may have ended (a failed write keeps draining): nothing to do.
                let _ = sender.send(entry);
            }
            Queue::Bounded(sender) => match sender.try_send(entry) {
                Ok(()) => {}
                Err(mpsc::TrySendError::Full(entry)) => {
                    let sw = Instant::now();
                    if put_interruptibly(sender, entry).is_err() {
                        // catch (InterruptedException e): a rate-limited warning; the interrupt
                        // status is set again and the entry is not queued.
                        if let Some(skipped) = ENQUEUE_INTERRUPTED_RATE_LIMIT.check(Instant::now())
                        {
                            blaze_util::server_logger::warning(
                                "com.google.devtools.build.lib.runtime.ExecutionGraphModule$ActionDumpWriter",
                                "enqueue",
                                &format!(
                                    "Interrupted while trying to put to queue{}",
                                    ENQUEUE_INTERRUPTED_RATE_LIMIT.log_context(skipped)
                                ),
                                Some("java.lang.InterruptedException"),
                            );
                        }
                        thread_interrupt::interrupt_current();
                    }
                    self.blocked_millis
                        .fetch_add(sw.elapsed().as_millis() as i64, Ordering::SeqCst);
                }
                Err(mpsc::TrySendError::Disconnected(_)) => {}
            },
        }
    }

    /// `enqueue(DiscoveredInputsEvent)`: the event's total time, added to the time of the
    /// action's first output.
    // Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:750 ActionDumpWriter.enqueue
    pub fn enqueue_discovered_inputs(
        &self,
        total_time_in_ms: i32,
        action_primary_output: Option<&ActionInputRef>,
        action_outputs: &[ActionInputRef],
    ) {
        // The other times from SpawnMetrics are not needed. The only instance of
        // DiscoveredInputsEvent sets only total and parse time, and to the same value.
        let first_output = get_first_output(action_primary_output, action_outputs)
            .unwrap_or_else(|| panic!("java.lang.NullPointerException"));
        let mut times = self.output_to_discover_inputs_time_ms.lock();
        let sum = times.get(&first_output).copied().unwrap_or(0);
        times.insert(first_output, sum.wrapping_add(total_time_in_ms));
    }

    /// `enqueue(Action, InputMetadataProvider, long, long)`: an action without spawns.
    // Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:760 ActionDumpWriter.enqueue
    pub fn enqueue_action(&self, action: &ActionNode<'_>, start_millis: i64, finish_millis: i64) {
        // This is here just to capture actions which don't have spawns. If we already know about
        // an output, don't also include it again.
        let first_output = get_first_output(action.primary_output.as_ref(), &action.outputs)
            .unwrap_or_else(|| panic!("java.lang.NullPointerException"));
        if self.output_to_node.lock().contains_key(&first_output) {
            return;
        }
        if action.mnemonic == "TestRunner" {
            // Test actions have a different primary output than their spawns, which would result
            // in them recording an extra node. See b/290959382. Since test actions should always
            // have spawns, we can just skip them here.
            return;
        }
        let node = self.action_to_node(action, start_millis, finish_millis);
        self.enqueue_bytes(QueueEntry::Data(node.to_byte_array()));
    }

    /// `enqueue(SpawnExecutedEvent)`.
    // Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:779 ActionDumpWriter.enqueue
    pub fn enqueue_spawn(&self, spawn: &SpawnNode<'_>) {
        let node = self.to_proto(spawn);
        self.enqueue_bytes(QueueEntry::Data(node.to_byte_array()));
    }

    /// `shutdown(logs)`: ends the writer thread and publishes the log.
    // Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:783 ActionDumpWriter.shutdown
    pub fn shutdown(
        &self,
        logs: Option<&mut BuildToolLogCollection>,
    ) -> Result<(), InterruptedException> {
        self.enqueue_bytes(QueueEntry::InvocationCompleted);
        let blocked_ms = self.blocked_millis.load(Ordering::SeqCst);
        if blocked_ms > 100 {
            blaze_util::bug_report::send_bug_report_throwable(&action_dump_queue_full_exception(
                blocked_ms,
            ));
        }
        // thread.join()
        let thread = self.thread.lock().take();
        if let Some(thread) = thread {
            if let Err(e) = join_interruptibly(&thread) {
                // The thread is still the writer's, as Java's field still holds it.
                *self.thread.lock() = Some(thread);
                return Err(e);
            }
            let _ = thread.join();
        }
        if let Some(logs) = logs {
            self.update_logs(logs);
        }
        Ok(())
    }

    /// `actionShared(SharedActionEvent)`: the transformed action's outputs map to the executed
    /// action's nodes (both lists in the order of the metadata maps' keys).
    // Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:795 ActionDumpWriter.actionShared
    // Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:802 ActionDumpWriter.copySharedArtifacts
    pub fn action_shared(&self, executed: &[Artifact], transformed: &[Artifact]) {
        use blaze_exec::actions::action_adapters::artifact_input;
        // Streams.forEachPair: up to the shorter stream.
        for (existing, shared) in executed.iter().zip(transformed) {
            let node = self
                .output_to_node
                .lock()
                .get(&artifact_input(existing))
                .copied();
            match node {
                Some(node) => {
                    self.output_to_node
                        .lock()
                        .insert(artifact_input(shared), node);
                }
                // With dependency type NONE `outputToNode` is never filled, so every shared
                // output gets here: a rate-limited server log warning, and the shared action has
                // no node.
                None => (self.log_unexpected)(&format!(
                    "No node for {} ({})",
                    existing,
                    existing
                        .get_owner()
                        .map(|l| l.get_canonical_form())
                        .unwrap_or_else(|| "null".to_owned())
                )),
            }
        }
    }

    // Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:936 FilesystemActionDumpWriter.updateLogs
    // Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:983 StreamingActionDumpWriter.updateLogs
    fn update_logs(&self, logs: &mut BuildToolLogCollection) {
        use blaze_buildtool::buildtool::build_result::{LocalFileCompression, LocalFileType};
        match &self.destination {
            DumpDestination::Filesystem(path) => {
                logs.add_local_file_with(
                    ACTION_DUMP_NAME,
                    path.clone(),
                    LocalFileType::PERFORMANCE_LOG,
                    LocalFileCompression::NONE,
                );
            }
            DumpDestination::Streaming => {
                logs.add_failed_uri_future(ACTION_DUMP_NAME, "No available uploader");
            }
            DumpDestination::Test => {}
        }
    }
}

/// `ActionDumpWriter.run()`: writes the entries until `INVOCATION_COMPLETED`, through a zstd
/// stream (the default level) and a 2 MiB `CodedOutputStream` buffer.
// Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:836 ActionDumpWriter.run
// Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:821 ActionDumpWriter.createCompressingOutputStream
fn run(out_stream: Box<dyn Write + Send>, receiver: mpsc::Receiver<QueueEntry>) {
    // Track when we receive the last entry in case there's a failure in the implied close().
    let mut received_last_entry = false;
    let result: io::Result<()> = (|| {
        // zstd compression at the default level (ZstdOutputStream's).
        let out = zstd::stream::write::Encoder::new(out_stream, 0)?;
        let mut coded_out = io::BufWriter::with_capacity(OUTPUT_BUFFER_SIZE, out);
        loop {
            match receiver.recv() {
                Ok(QueueEntry::Data(data)) => {
                    // codedOut.writeByteArrayNoTag(data): the length as a varint, then the bytes.
                    let mut len = Vec::new();
                    prost::encoding::encode_varint(data.len() as u64, &mut len);
                    coded_out.write_all(&len)?;
                    coded_out.write_all(&data)?;
                }
                Ok(QueueEntry::InvocationCompleted) | Err(_) => break,
            }
        }
        received_last_entry = true;
        coded_out.flush()?;
        let out = coded_out
            .into_inner()
            .map_err(|e| io::Error::other(e.to_string()))?;
        // try-with-resources: close() ends the zstd frame and closes the stream.
        let mut inner = out.finish()?;
        inner.flush()
    })();
    if let Err(e) = result {
        // Fixing b/117951060 should mitigate, but may happen regardless.
        blaze_util::server_logger::warning(
            "com.google.devtools.build.lib.runtime.ExecutionGraphModule$ActionDumpWriter",
            "run",
            "Failure writing action dump",
            Some(&e.to_string()),
        );
        if !received_last_entry {
            // We keep emptying the queue to avoid OOMs or blocking, but we can't write anything.
            while let Ok(QueueEntry::Data(_)) = receiver.recv() {}
        }
    }
}

// Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:466 ActionDumpWriter.setFieldsFromOwner
fn set_fields_from_owner(node: &mut Node, label: Option<&str>, target_kind: Option<&str>) {
    if let Some(target_kind) = target_kind {
        node.rule_class = target_kind.to_owned();
    }
    if let Some(label) = label {
        node.target_label = label.to_owned();
    }
}

/// `getFirstOutput(metadata, outputs)`: the first output, else the metadata's primary output
/// (which can be null).
// Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:554 ActionDumpWriter.getFirstOutput
fn get_first_output(
    metadata_primary_output: Option<&ActionInputRef>,
    outputs: &[ActionInputRef],
) -> Option<ActionInputRef> {
    outputs.first().or(metadata_primary_output).cloned()
}

/// The module's state for the running command.
#[derive(Default)]
struct ModuleState {
    include_change_pruned_actions: bool,
    writer: Option<Arc<ActionDumpWriter>>,
    /// What `createActionDumpWriter(env)` reads from the command.
    command: Option<CommandSettings>,
    /// `nanosToMillis`, reset by `beforeCommand`.
    nanos_to_millis: Option<Arc<dyn Fn(i64) -> i64 + Send + Sync>>,
    /// `graph`: the Skyframe graph the change-pruned actions are looked up in, set at the start
    /// of execution when `--experimental_execution_graph_include_change_pruned_actions` is set.
    ///
    /// PORT: held weakly, as the critical path's graph (`commands::build`
    /// `executor_init_build_summary_stats`) and build_remote.rs's are: the evaluator reaches this
    /// state through the event bus that its progress receiver posts to, so a strong hold would
    /// make the evaluator own itself. A graph already dropped reads as Java's `graph == null`.
    graph: Option<Weak<dyn blaze_skyframe::WalkableGraph>>,
    /// The graph of `env.getSkyframeExecutor()`.
    ///
    /// PORT: Blaze's build command creates its `SkyframeExecutor` itself
    /// (`commands::build`), so the command environment has none; the command hands the
    /// executor's graph over with [`set_skyframe_executor_graph`]. Cleared with `env = null`
    /// in `shutdown`. Held weakly, as `graph` is.
    skyframe_executor_graph: Option<Weak<dyn blaze_skyframe::WalkableGraph>>,
}

#[derive(Clone)]
struct CommandSettings {
    module_environment: BlazeModuleEnvironment,
    options: ExecutionGraphModuleExecutionGraphOptions,
    streaming_log_file_uploads: bool,
    local_lockfree_output: bool,
    output_base: Path,
}

/// The module's state, shared with its subscriber and with [`build_complete`].
static STATE: Mutex<Option<Arc<Mutex<ModuleState>>>> = Mutex::new(None);

/// Blaze module that writes a partial execution graph with performance data.
// Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:99 ExecutionGraphModule
#[derive(Default)]
pub struct ExecutionGraphModule {
    state: Arc<Mutex<ModuleState>>,
    /// `executionStarted`: only for Skymeld, there may be multiple events and only the first
    /// one counts.
    execution_started: Arc<AtomicBool>,
}

impl ExecutionGraphModule {
    // Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:222 ExecutionGraphModule.beforeCommand
    pub fn before_command(&self, env: &CommandEnvironment) {
        *STATE.lock() = Some(self.state.clone());
        let mut state = self.state.lock();
        // The offset between monotonic and wall clock time may change between commands.
        let clock = blaze_events::blaze_clock::instance();
        state.nanos_to_millis = Some(Arc::new(
            blaze_events::blaze_clock::create_nanos_to_millis_since_epoch_converter(&*clock),
        ));
        state.command = None;

        if env.get_command().build_phase.executes() {
            let options = env
                .get_options()
                .get_options::<ExecutionGraphModuleExecutionGraphOptions>()
                .unwrap_or_else(|| {
                    panic!(
                        "java.lang.NullPointerException: ExecutionGraphOptions must be present \
                         for ExecutionGraphModule"
                    )
                });
            if options.enable_execution_graph_log {
                state.command = Some(CommandSettings {
                    module_environment: env.get_blaze_module_environment().clone(),
                    options: options.clone(),
                    streaming_log_file_uploads: env
                        .get_options()
                        .get_options::<blaze_optdefs::misc::build_event_protocol_options::BuildEventProtocolOptions>()
                        .is_some_and(|o| o.streaming_log_file_uploads),
                    local_lockfree_output: env
                        .get_options()
                        .get_options::<blaze_optdefs::misc::local_execution_options::LocalExecutionOptions>()
                        .is_some_and(|o| o.local_lockfree_output),
                    output_base: env.get_output_base().clone(),
                });
                self.execution_started.store(false, Ordering::SeqCst);
                env.get_event_bus()
                    .register(Arc::new(ExecutionGraphSubscriber {
                        state: self.state.clone(),
                        execution_started: self.execution_started.clone(),
                    }));
            } else if !options.execution_graph_log_path.trim().is_empty() {
                env.get_blaze_module_environment()
                    .exit(AbruptExitException::new(
                    crate::exit_code::DetailedExitCode::of_exit_code(
                        crate::exit_code::ExitCode::COMMAND_LINE_ERROR,
                        FailureDetail {
                            message: "experimental_execution_graph_log_path cannot be set when \
                                      experimental_enable_execution_graph_log is false"
                                .to_owned(),
                            category: Some(Category::BuildReport(failure_details::BuildReport {
                                code: failure_details::build_report::Code::BuildReportWriteFailed
                                    as i32,
                            })),
                        },
                    ),
                ));
            }

            state.include_change_pruned_actions = options.include_change_pruned_actions;
        }
    }

    // Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:403 ExecutionGraphModule.afterCommand
    pub fn after_command(&self) -> Result<(), AbruptExitException> {
        // Defensively shut down in case we failed to do so under normal operation.
        let result = shutdown(&self.state, None);
        *STATE.lock() = None;
        result.map_err(|e| {
            crate::interrupted_failure_details::abrupt_exit_exception_with_cause(
                "action dump shutdown interrupted",
                Arc::new(e),
            )
        })
    }
}

/// Hands the module the graph of the command's `SkyframeExecutor` (what
/// `env.getSkyframeExecutor()` returns in Java); a no-op when the module has no command.
// Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:267 ExecutionGraphModule.handleExecutionBegin (env.getSkyframeExecutor())
pub fn set_skyframe_executor_graph(graph: Arc<dyn blaze_skyframe::WalkableGraph>) {
    let state = STATE.lock().clone();
    if let Some(state) = state {
        state.lock().skyframe_executor_graph = Some(Arc::downgrade(&graph));
    }
}

/// `ExecutionGraphModule.buildComplete(BuildCompleteEvent)`: shuts the writer down and lists the
/// log in `logs`.
// Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:291 ExecutionGraphModule.buildComplete
pub fn build_complete(logs: &mut BuildToolLogCollection) {
    let state = STATE.lock().clone();
    if let Some(state) = state
        && let Err(e) = shutdown(&state, Some(logs))
    {
        thread_interrupt::interrupt_current();
        // Env might be set to null by a concurrent call to shutdown (via afterCommand).
        let local_env = state.lock().command.clone();
        if let Some(local_env) = local_env {
            // Inform environment that we were interrupted: this can override the existing exit
            // code in some cases when the environment "finalizes" the exit code.
            local_env.module_environment.exit(
                crate::interrupted_failure_details::abrupt_exit_exception_with_cause(
                    "action dump shutdown interrupted",
                    Arc::new(e),
                ),
            );
        }
    }
}

// Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:412 ExecutionGraphModule.shutdown
fn shutdown(
    state: &Arc<Mutex<ModuleState>>,
    logs: Option<&mut BuildToolLogCollection>,
) -> Result<(), InterruptedException> {
    // Writer might be set to null by a concurrent call to shutdown (via afterCommand).
    let local_writer = state.lock().writer.take();
    // Writer might never have been set if the execution phase never happened.
    let result = match local_writer {
        Some(writer) => writer.shutdown(logs),
        None => Ok(()),
    };
    // finally: env = null; graph = null.
    let mut state = state.lock();
    state.command = None;
    state.skyframe_executor_graph = None;
    state.graph = None;
    result
}

/// `logger.atWarning().atMostEvery(10, SECONDS)` of `ActionDumpWriter.enqueue`.
static ENQUEUE_INTERRUPTED_RATE_LIMIT: blaze_util::rate_limit::RateLimitPeriod =
    blaze_util::rate_limit::RateLimitPeriod::new(10, blaze_util::rate_limit::TimeUnit::SECONDS);

/// `LinkedBlockingQueue.put` on a full queue: waits for room. An interrupt of the waiting thread
/// (or one already set when the call starts) ends it with `InterruptedException` and clears the
/// interrupt status.
///
/// PORT: std's `SyncSender::send` cannot be woken by an interrupt, so the wait retries `try_send`
/// between [`thread_interrupt::wait_readable`]'s interruptible short sleeps. A writer thread that
/// has ended (its receiver dropped) takes nothing more, as before.
// Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:741 ActionDumpWriter.enqueue
fn put_interruptibly(
    sender: &mpsc::SyncSender<QueueEntry>,
    mut entry: QueueEntry,
) -> Result<(), InterruptedException> {
    loop {
        if thread_interrupt::interrupted() {
            return Err(InterruptedException);
        }
        match sender.try_send(entry) {
            Ok(()) | Err(mpsc::TrySendError::Disconnected(_)) => return Ok(()),
            Err(mpsc::TrySendError::Full(e)) => {
                entry = e;
                thread_interrupt::wait_readable(None, None)?;
            }
        }
    }
}

/// `Thread.join()`: waits while the thread is alive. An interrupt of the waiting thread ends the
/// wait with `InterruptedException` and clears the interrupt status; a thread that has already
/// ended is joined without looking at the interrupt status, since Java waits only while the
/// thread is alive.
///
/// PORT: std's `JoinHandle::join` cannot be woken by an interrupt, so the wait checks
/// `is_finished` between [`thread_interrupt::wait_readable`]'s interruptible short sleeps.
// Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:789 ActionDumpWriter.shutdown
fn join_interruptibly(thread: &std::thread::JoinHandle<()>) -> Result<(), InterruptedException> {
    while !thread.is_finished() {
        thread_interrupt::wait_readable(None, None)?;
    }
    Ok(())
}

/// The `@Subscribe` methods of [`ExecutionGraphModule`].
struct ExecutionGraphSubscriber {
    state: Arc<Mutex<ModuleState>>,
    execution_started: Arc<AtomicBool>,
}

impl ExecutionGraphSubscriber {
    fn writer(&self) -> Option<Arc<ActionDumpWriter>> {
        self.state.lock().writer.clone()
    }

    // Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:265 ExecutionGraphModule.handleExecutionBegin
    fn handle_execution_begin(&self) {
        {
            let mut state = self.state.lock();
            if state.include_change_pruned_actions {
                // SkyframeExecutorWrappingWalkableGraph.of(env.getSkyframeExecutor())
                state.graph = state.skyframe_executor_graph.clone();
            }
        }
        let settings = self.state.lock().command.clone();
        let Some(settings) = settings else {
            return;
        };
        // Defer creation of writer until the start of the execution phase: the writer's
        // consumer thread spends 4MB on buffer space, and we want to start the writer only when
        // we have the guarantee we'll shut it down in buildComplete.
        match create_action_dump_writer(&settings) {
            Ok(writer) => self.state.lock().writer = Some(writer),
            Err((path, e)) => {
                // ActionDumpFileCreationException: "could not create new action dump file on
                // filesystem at path: " + path, with the IOException as its cause.
                let _ = (path, e);
                settings.module_environment.exit(AbruptExitException::new(
                    crate::exit_code::DetailedExitCode::of(FailureDetail {
                        message: "could not open action dump file for writing".to_owned(),
                        category: Some(Category::BuildReport(failure_details::BuildReport {
                            code: failure_details::build_report::Code::BuildReportWriteFailed
                                as i32,
                        })),
                    }),
                ));
            }
        }
    }

    // Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:365 ExecutionGraphModule.actionEvent
    fn action_event(
        &self,
        action: &blaze_actions::actions::action::ActionRef,
        input_metadata_provider: Option<&dyn InputMetadataProvider>,
        start: Instant,
        finish: Instant,
    ) {
        self.action_event_nanos(
            action,
            input_metadata_provider,
            blaze_events::nano_time_of(start),
            blaze_events::nano_time_of(finish),
        );
    }

    /// `actionEvent` with the times as `System.nanoTime()` values (`ActionChangePrunedEvent`
    /// carries its finish time so).
    // Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:365 ExecutionGraphModule.actionEvent
    fn action_event_nanos(
        &self,
        action: &blaze_actions::actions::action::ActionRef,
        input_metadata_provider: Option<&dyn InputMetadataProvider>,
        nano_time_start: i64,
        nano_time_finish: i64,
    ) {
        let Some(writer) = self.writer() else {
            return;
        };
        let converter = self
            .state
            .lock()
            .nanos_to_millis
            .clone()
            .expect("set by beforeCommand");
        let node = action_node(action, input_metadata_provider);
        writer.enqueue_action(
            &node,
            converter(nano_time_start),
            converter(nano_time_finish),
        );
    }

    // Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:333 ExecutionGraphModule.actionChangePruned
    fn action_change_pruned(&self, event: &blaze_sky_exec::events::ActionChangePrunedEvent) {
        let graph = self.state.lock().graph.as_ref().and_then(Weak::upgrade);
        let Some(graph) = graph else {
            return;
        };
        let action = crate::commands::print_action::get_action(&*graph, &event.action_lookup_data);
        // `instanceof Action`: an action template is only an ActionAnalysisMetadata.
        if blaze_exec::actions::action_template::as_action_template(&*action).is_some() {
            return;
        }
        // TODO(chiwang): Handle runfiles for change-pruned actions.
        self.action_event_nanos(
            &action,
            /* input_metadata_provider= */ None,
            event.finish_time_nanos,
            event.finish_time_nanos,
        );
    }
}

/// An action's node inputs.
fn action_node<'a>(
    action: &blaze_actions::actions::action::ActionRef,
    input_metadata_provider: Option<&'a dyn InputMetadataProvider>,
) -> ActionNode<'a> {
    use blaze_exec::actions::action_adapters::artifact_input;
    let owner = action.get_owner();
    ActionNode {
        description: action.pretty_print(),
        mnemonic: action.get_mnemonic(),
        owner_label: owner.get_label().map(|l| l.to_string()),
        owner_target_kind: Some(owner.get_target_kind().to_owned()),
        outputs: action.get_outputs().iter().map(artifact_input).collect(),
        primary_output: Some(artifact_input(&action.get_primary_output())),
        inputs: action
            .get_inputs()
            .to_list()
            .iter()
            .map(artifact_input)
            .collect(),
        input_metadata_provider,
    }
}

impl blaze_events::EventBus for ExecutionGraphSubscriber {
    fn post(&self, event: Arc<dyn blaze_events::Postable>) {
        let event: &dyn std::any::Any = event.as_ref();
        // Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:254 ExecutionGraphModule.executionPhaseStarting
        if event
            .downcast_ref::<blaze_buildtool::buildtool::buildevent::ExecutionStartingEvent>()
            .is_some()
        {
            self.handle_execution_begin();
        // Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:259 ExecutionGraphModule.someExecutionStarted
        } else if event
            .downcast_ref::<blaze_sky_exec::events::SomeExecutionStartedEvent>()
            .is_some()
        {
            if self
                .execution_started
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                self.handle_execution_begin();
            }
        // Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:313 ExecutionGraphModule.discoverInputs
        } else if let Some(e) =
            event.downcast_ref::<blaze_sky_exec::events::DiscoveredInputsEvent>()
        {
            if let Some(writer) = self.writer() {
                use blaze_exec::actions::action_adapters::artifact_input;
                let outputs: Vec<ActionInputRef> =
                    e.action.get_outputs().iter().map(artifact_input).collect();
                writer.enqueue_discovered_inputs(
                    e.metrics.total_time_in_ms,
                    Some(&artifact_input(&e.action.get_primary_output())),
                    &outputs,
                );
            }
        // Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:323 ExecutionGraphModule.actionComplete
        } else if let Some(e) =
            event.downcast_ref::<blaze_sky_exec::events::ActionCompletionEvent>()
        {
            self.action_event(
                &e.action,
                e.input_metadata_provider.as_deref(),
                e.related_time_start,
                e.finish_time,
            );
        // Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:333 ExecutionGraphModule.actionChangePruned
        } else if let Some(e) =
            event.downcast_ref::<blaze_sky_exec::events::ActionChangePrunedEvent>()
        {
            self.action_change_pruned(e);
        // Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:357 ExecutionGraphModule.actionCached
        } else if let Some(e) =
            event.downcast_ref::<blaze_sky_exec::skyframe_action_executor::CachedActionEvent>()
        {
            self.action_event(
                &e.action,
                e.input_metadata_provider.as_deref(),
                e.nano_time_start,
                e.nano_time_finish,
            );
        // Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:382 ExecutionGraphModule.actionShared
        } else if let Some(e) = event.downcast_ref::<blaze_sky_exec::events::SharedActionEvent>() {
            if let Some(writer) = self.writer() {
                // copySharedArtifacts of the file values, then of the tree artifact values (the
                // keys in each map's order).
                let executed_files: Vec<Artifact> =
                    e.executed.get_all_file_values().keys().cloned().collect();
                let transformed_files: Vec<Artifact> = e
                    .transformed
                    .get_all_file_values()
                    .keys()
                    .cloned()
                    .collect();
                writer.action_shared(&executed_files, &transformed_files);
                let executed_trees: Vec<Artifact> = e
                    .executed
                    .get_all_tree_artifact_values()
                    .keys()
                    .cloned()
                    .collect();
                let transformed_trees: Vec<Artifact> = e
                    .transformed
                    .get_all_tree_artifact_values()
                    .keys()
                    .cloned()
                    .collect();
                writer.action_shared(&executed_trees, &transformed_trees);
            }
        // Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:391 ExecutionGraphModule.spawnExecuted
        } else if let Some(e) =
            event.downcast_ref::<blaze_exec::exec::action_execution_context::SpawnExecutedEvent>()
        {
            // Writer might be modified by a concurrent call to shutdown.
            let Some(writer) = self.writer() else {
                return;
            };
            let result = e.get_spawn_result();
            let owner = e.get_action_owner();
            let start_millis = e
                .get_start_time_instant()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            let spawn = SpawnNode {
                description: e.get_action_pretty_print(),
                mnemonic: e.get_spawn_mnemonic(),
                runner: result.get_runner_name(),
                runner_subtype: result.get_runner_subtype(),
                identifier: e.get_spawn_identifier(),
                owner_label: owner.get_label().map(|l| l.to_string()),
                owner_target_kind: Some(owner.get_target_kind()),
                metrics: result.get_metrics(),
                start_millis,
                resource_owner_primary_output: e.get_action_primary_output().cloned(),
                output_files: e.get_spawn_output_files(),
                output_edges: e.get_spawn_output_files(),
                input_files: e.get_spawn_input_files().to_list().to_vec(),
                input_metadata_provider: e.get_input_metadata_provider().map(|p| &**p),
            };
            writer.enqueue_spawn(&spawn);
        }
    }
}

// Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:874 ExecutionGraphModule.createActionDumpWriter
fn create_action_dump_writer(
    settings: &CommandSettings,
) -> Result<Arc<ActionDumpWriter>, (Path, io::Error)> {
    let options = &settings.options;
    if settings.streaming_log_file_uploads && options.execution_graph_log_path.trim().is_empty() {
        // newUploader(env, bepOptions).startUpload(PERFORMANCE_LOG, null): EMPTY_UPLOAD (see
        // DumpDestination::Streaming).
        return Ok(ActionDumpWriter::new(
            settings.local_lockfree_output,
            options.log_file_write_edges,
            Box::new(io::sink()),
            options.dep_type,
            options.queue_size,
            DumpDestination::Streaming,
        ));
    }

    let mut path = options.execution_graph_log_path.as_str();
    if path.trim().is_empty() {
        path = ACTION_DUMP_NAME;
    }
    let action_graph_file = settings.output_base.get_relative_str(path);
    let out = action_graph_file
        .get_output_stream()
        .map_err(|e| (action_graph_file.clone(), e))?;
    Ok(ActionDumpWriter::new(
        settings.local_lockfree_output,
        options.log_file_write_edges,
        out,
        options.dep_type,
        options.queue_size,
        DumpDestination::Filesystem(action_graph_file),
    ))
}

#[cfg(test)]
mod tests {
    //! Port of `src/test/java/com/google/devtools/build/lib/runtime/ExecutionGraphModuleTest.java`,
    //! on the writer: each Java test posts events to the module, whose handlers call the writer
    //! with what the events carry ([`SpawnNode`], [`ActionNode`]).

    use super::*;
    use blaze_exec::actions::action_input::BasicActionInput;
    use blaze_exec::actions::spawn_metrics::ExecKind;

    /// A writer whose compressed stream goes to a buffer (`startLogging`).
    fn start_logging(
        local_lock_free_output_enabled: bool,
        dep_type: DependencyInfo,
        bug_reporter: Option<Arc<dyn Fn(&str) + Send + Sync>>,
    ) -> (Arc<ActionDumpWriter>, Arc<parking_lot::Mutex<Vec<u8>>>) {
        let buffer = Arc::new(parking_lot::Mutex::new(Vec::new()));
        struct Buf(Arc<parking_lot::Mutex<Vec<u8>>>);
        impl Write for Buf {
            fn write(&mut self, b: &[u8]) -> io::Result<usize> {
                self.0.lock().extend_from_slice(b);
                Ok(b.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let mut writer = ActionDumpWriter::new(
            local_lock_free_output_enabled,
            /* log_file_write_edges= */ false,
            Box::new(Buf(buffer.clone())),
            dep_type,
            -1,
            DumpDestination::Test,
        );
        if let Some(reporter) = bug_reporter {
            Arc::get_mut(&mut writer)
                .expect("not shared yet")
                .non_fatal_bug_reporter = reporter;
        }
        (writer, buffer)
    }

    /// The nodes of a dump (`parse`).
    fn parse(buffer: &parking_lot::Mutex<Vec<u8>>) -> Vec<Node> {
        let data = zstd::stream::decode_all(&buffer.lock()[..]).unwrap();
        let mut nodes = Vec::new();
        let mut rest = &data[..];
        while !rest.is_empty() {
            let node: Node = prost::Message::decode_length_delimited(&mut rest).unwrap();
            nodes.push(node);
        }
        nodes
    }

    fn input(path: &str) -> ActionInputRef {
        ActionInputRef::new(BasicActionInput::from_path(path))
    }

    fn metrics(kind: ExecKind, total: i32) -> SpawnMetrics {
        SpawnMetrics {
            total_time_in_ms: total,
            ..SpawnMetrics::for_exec(kind)
        }
    }

    /// The spawn of `FakeOwnerWithPrimaryOutput("Mnemonic", "Progress message", label, out)`.
    fn spawn<'a>(
        label: &str,
        outputs: &'a [ActionInputRef],
        inputs: Vec<ActionInputRef>,
        metrics: &'a SpawnMetrics,
        runner: &'a str,
        start_millis: i64,
        identifier: &'a str,
    ) -> SpawnNode<'a> {
        SpawnNode {
            description: "action 'Progress message'",
            mnemonic: "Mnemonic",
            runner,
            runner_subtype: "",
            identifier: Some(identifier),
            owner_label: Some(label.to_owned()),
            owner_target_kind: Some("dummy-target-kind"),
            metrics,
            start_millis,
            resource_owner_primary_output: outputs.first().cloned(),
            output_files: outputs,
            output_edges: outputs,
            input_files: inputs,
            input_metadata_provider: None,
        }
    }

    /// `executionGraphNodeBuilderForSpawnBuilderSpawn()` with the metrics of a spawn that only
    /// has a total time.
    fn spawn_builder_node(
        index: i32,
        start: i64,
        total: i32,
        runner: &str,
        identifier: &str,
    ) -> Node {
        Node {
            description: "action 'progress message'".to_owned(),
            target_label: "//dummy:label".to_owned(),
            mnemonic: "Mnemonic".to_owned(),
            rule_class: "dummy-target-kind".to_owned(),
            runner_subtype: String::new(),
            index,
            runner: runner.to_owned(),
            identifier: identifier.to_owned(),
            metrics: Some(Metrics {
                start_timestamp_millis: start,
                duration_millis: total,
                other_millis: total,
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    /// `new SpawnBuilder().withOwnerPrimaryOutput(output)`: a spawn of the `//dummy:label`
    /// owner with no outputs of its own.
    fn spawn_builder_spawn<'a>(
        primary_output: &ActionInputRef,
        inputs: Vec<ActionInputRef>,
        metrics: &'a SpawnMetrics,
        runner: &'a str,
        start_millis: i64,
        identifier: &'a str,
    ) -> SpawnNode<'a> {
        SpawnNode {
            description: "action 'progress message'",
            mnemonic: "Mnemonic",
            runner,
            runner_subtype: "",
            identifier: Some(identifier),
            owner_label: Some("//dummy:label".to_owned()),
            owner_target_kind: Some("dummy-target-kind"),
            metrics,
            start_millis,
            resource_owner_primary_output: Some(primary_output.clone()),
            output_files: &[],
            output_edges: &[],
            input_files: inputs,
            input_metadata_provider: None,
        }
    }

    /// `new ActionsTestUtil.NullAction(output)`.
    fn null_action(output: &ActionInputRef) -> ActionNode<'static> {
        ActionNode {
            description: "action 'Null'".to_owned(),
            mnemonic: "Null".to_owned(),
            owner_label: Some("//null/action:owner".to_owned()),
            owner_target_kind: Some("dummy-kind".to_owned()),
            outputs: vec![output.clone()],
            primary_output: Some(output.clone()),
            inputs: Vec::new(),
            input_metadata_provider: None,
        }
    }

    /// `ActionsTestUtil.NULL_ARTIFACT_OWNER`.
    #[derive(Clone, Debug, PartialEq, Eq, Hash)]
    struct NullArtifactOwner;

    impl std::fmt::Display for NullArtifactOwner {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("NULL_ARTIFACT_OWNER")
        }
    }

    impl blaze_actions::actions::action_lookup::ActionLookupKey for NullArtifactOwner {
        fn get_label(&self) -> Option<blaze_cmdline::Label> {
            Some(blaze_cmdline::Label::parse_canonical("//null/action:owner").unwrap())
        }
        fn get_configuration_checksum(&self) -> Option<String> {
            None
        }
        fn function_name(&self) -> &'static str {
            "NULL_ARTIFACT_OWNER"
        }
        fn key_equals(
            &self,
            other: &dyn blaze_actions::actions::action_lookup::ActionLookupKey,
        ) -> bool {
            other.as_any().is::<NullArtifactOwner>()
        }
        fn key_hash(&self) -> u64 {
            0
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
    }

    /// `getBinArtifactWithNoOwner(rootRelativePath)` with the null action owner.
    fn bin_artifact(root_relative_path: &str) -> Artifact {
        use blaze_vfs::{DigestHashFunction, PathFragment, UnixFileSystem};
        let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
        let exec_root = Path::create(PathFragment::create("/execroot/_main"), &fs);
        let root = blaze_actions::ArtifactRoot::as_derived_root(
            &exec_root,
            blaze_actions::actions::artifact_root::RootType::OUTPUT,
            &["bazel-out", "k8-fastbuild", "bin"],
        );
        let exec_path = root.get_exec_path().get_relative_str(root_relative_path);
        Artifact::create_derived_artifact(
            root,
            exec_path,
            blaze_actions::actions::action_lookup::ActionLookupKeyRef::new(NullArtifactOwner),
        )
    }

    /// Review 52a EG-1: with dependency type NONE no output has a node, so a shared action logs
    /// Java's "Unexpected state" warning (BugReport.logUnexpected) for its outputs and gets no
    /// node; the dump goes on.
    #[test]
    fn shared_action_without_nodes_logs_unexpected_state() {
        let (mut writer, buffer) = start_logging(false, DependencyInfo::NONE, None);
        let logged = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
        let sink = logged.clone();
        Arc::get_mut(&mut writer)
            .expect("not shared yet")
            .log_unexpected = Arc::new(move |m: &str| sink.lock().push(m.to_owned()));
        let executed = [bin_artifact("t.shared")];
        let transformed = [bin_artifact("t.shared")];
        writer.action_shared(&executed, &transformed);
        writer.shutdown(None).expect("not interrupted");
        assert_eq!(
            *logged.lock(),
            [
                "No node for File:[[<execution_root>]bazel-out/k8-fastbuild/bin]t.shared (//null/action:owner)"
            ]
        );
        assert!(parse(&buffer).is_empty());
    }

    // Java: src/test/java/com/google/devtools/build/lib/runtime/ExecutionGraphModuleTest.java:120 ExecutionGraphModuleTest.testOneSpawn
    #[test]
    fn test_one_spawn() {
        let (writer, buffer) = start_logging(false, DependencyInfo::NONE, None);
        let outputs = [input("output/foo/out")];
        let m = SpawnMetrics {
            execution_wall_time_in_ms: 2345,
            process_outputs_time_in_ms: 3456,
            ..metrics(ExecKind::Local, 1234)
        };
        writer.enqueue_spawn(&spawn(
            "//foo:foo",
            &outputs,
            vec![],
            &m,
            "local",
            1_700_000_000_000,
            "foo",
        ));
        writer.shutdown(None).expect("not interrupted");
        let nodes = parse(&buffer);
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].target_label, "//foo:foo");
        assert_eq!(nodes[0].mnemonic, "Mnemonic");
        let metrics = nodes[0].metrics.as_ref().unwrap();
        assert_eq!(metrics.duration_millis, 1234);
        assert_eq!(metrics.fetch_millis, 0);
        assert_eq!(metrics.process_outputs_millis, 3456);
        assert_eq!(metrics.start_timestamp_millis, 1_700_000_000_000);
        assert_eq!(nodes[0].index, 0);
        assert!(nodes[0].dependent_index.is_empty());
        assert_eq!(nodes[0].identifier, "foo");
    }

    // Java: src/test/java/com/google/devtools/build/lib/runtime/ExecutionGraphModuleTest.java:174 ExecutionGraphModuleTest.testSpawnWithDiscoverInputs
    #[test]
    fn test_spawn_with_discover_inputs() {
        let (writer, buffer) = start_logging(false, DependencyInfo::NONE, None);
        let out = input("output/foo/out");
        let outputs = [out.clone()];
        let m = SpawnMetrics {
            execution_wall_time_in_ms: 2345,
            process_outputs_time_in_ms: 3456,
            parse_time_in_ms: 2000,
            ..metrics(ExecKind::Local, 1234)
        };
        // DiscoveredInputsEvent(forOtherExec().setParseTimeInMs(987).setTotalTimeInMs(987),
        // NullAction(out), 0).
        writer.enqueue_discovered_inputs(987, Some(&out), &outputs);
        writer.enqueue_spawn(&spawn(
            "//foo:foo",
            &outputs,
            vec![],
            &m,
            "local",
            999_888_777,
            "foo",
        ));
        writer.shutdown(None).expect("not interrupted");
        let nodes = parse(&buffer);
        let metrics = nodes[0].metrics.as_ref().unwrap();
        assert_eq!(metrics.duration_millis, 2221);
        assert_eq!(metrics.fetch_millis, 0);
        assert_eq!(metrics.process_millis, 2345);
        assert_eq!(metrics.process_outputs_millis, 3456);
        assert_eq!(metrics.parse_millis, 2000);
        assert_eq!(metrics.discover_inputs_millis, 987);
        assert_eq!(nodes[0].identifier, "foo");
    }

    // Java: src/test/java/com/google/devtools/build/lib/runtime/ExecutionGraphModuleTest.java:231 ExecutionGraphModuleTest.actionDepsWithThreeSpawns
    #[test]
    fn action_deps_with_three_spawns() {
        let (writer, buffer) = start_logging(false, DependencyInfo::ALL, None);
        let out1 = [input("output/foo/out1")];
        let out2 = [input("output/foo/out2")];
        let out_top = [input("output/foo/out.top")];
        let m = SpawnMetrics {
            execution_wall_time_in_ms: 2345,
            process_outputs_time_in_ms: 3456,
            ..metrics(ExecKind::Local, 1234)
        };
        let start = 1_700_000_000_000;
        writer.enqueue_spawn(&spawn(
            "//foo:foo",
            &out1,
            vec![],
            &m,
            "local",
            start,
            "out1",
        ));
        writer.enqueue_spawn(&spawn(
            "//foo:foo",
            &out2,
            vec![],
            &m,
            "local",
            start,
            "out2",
        ));
        writer.enqueue_spawn(&spawn(
            "//foo:foo",
            &out_top,
            vec![out1[0].clone(), out2[0].clone()],
            &m,
            "local",
            start,
            "top",
        ));
        writer.shutdown(None).expect("not interrupted");
        let nodes = parse(&buffer);
        assert_eq!(nodes.len(), 3);
        assert_eq!(nodes[0].index, 0);
        assert!(nodes[0].dependent_index.is_empty());
        assert_eq!(nodes[1].index, 1);
        assert!(nodes[1].dependent_index.is_empty());
        assert_eq!(nodes[2].index, 2);
        assert_eq!(nodes[2].dependent_index, vec![0, 1]);
    }

    // Java: src/test/java/com/google/devtools/build/lib/runtime/ExecutionGraphModuleTest.java:327 ExecutionGraphModuleTest.changePruning_hasEdgesToPrunedSpawn
    ///
    /// PORT: Java's graph returns its `ActionLookupValue` for any `ActionLookupKey` and the event
    /// names `NULL_ACTION_LOOKUP_DATA`. The port reads an owner's actions by the key's type
    /// (`print_action::get_action` through `owner_actions`, every owner type the build creates),
    /// so the event names
    /// the coverage report key and the graph holds a `CoverageReportValue` (a
    /// `BasicActionLookupValue`, like Java's anonymous value). `MockAction(out1 -> out2)` is
    /// `NullAction(out1 -> out2)`: both have `NULL_ACTION_OWNER`, the only part read here. The
    /// spawns are enqueued as the module's `spawnExecuted` does (see the other tests).
    #[test]
    fn change_pruning_has_edges_to_pruned_spawn() {
        use blaze_analysis::coverage_report_value::{COVERAGE_REPORT_KEY, CoverageReportValue};
        use blaze_events::EventBus as _;
        use blaze_exec::actions::action_adapters::artifact_input;
        use blaze_skyframe::{SkyError, SkyKey, SkyValue};

        struct FakeGraph(blaze_actions::actions::action::ActionRef);
        impl blaze_skyframe::WalkableGraph for FakeGraph {
            fn get_value(&self, _key: &SkyKey) -> Option<SkyValue> {
                Some(Arc::new(CoverageReportValue {
                    actions: vec![self.0.clone()],
                }))
            }
            fn get_successful_values(&self, _keys: &[SkyKey]) -> Vec<(SkyKey, SkyValue)> {
                panic!("UnsupportedOperationException")
            }
            fn get_missing_and_exceptions(
                &self,
                _keys: &[SkyKey],
            ) -> Vec<(SkyKey, Option<SkyError>)> {
                panic!("UnsupportedOperationException")
            }
            fn get_exception(&self, _key: &SkyKey) -> Option<SkyError> {
                panic!("UnsupportedOperationException")
            }
            fn is_cycle(&self, _key: &SkyKey) -> bool {
                panic!("UnsupportedOperationException")
            }
            fn get_direct_deps(&self, _key: &SkyKey) -> Vec<SkyKey> {
                panic!("UnsupportedOperationException")
            }
            fn get_reverse_deps(&self, _keys: &[SkyKey]) -> Vec<(SkyKey, Vec<SkyKey>)> {
                panic!("UnsupportedOperationException")
            }
        }

        let out1 = bin_artifact("foo/out1");
        let out2 = bin_artifact("foo/out2");
        let out3 = bin_artifact("foo/out3");
        let action_out2: blaze_actions::actions::action::ActionRef = Arc::new(
            blaze_sky_top::testing::actions_test_util::NullAction::with_inputs_and_outputs(
                vec![out1.clone()],
                vec![out2.clone()],
            ),
        );
        let m = SpawnMetrics {
            execution_wall_time_in_ms: 2345,
            process_outputs_time_in_ms: 3456,
            ..metrics(ExecKind::Local, 1234)
        };

        // module.setGraph(...); startLogging(eventBus, uuid, buffer, DependencyInfo.ALL).
        let (writer, buffer) = start_logging(false, DependencyInfo::ALL, None);
        let clock = blaze_events::blaze_clock::instance();
        let fake_graph: Arc<dyn blaze_skyframe::WalkableGraph> = Arc::new(FakeGraph(action_out2));
        let subscriber = ExecutionGraphSubscriber {
            state: Arc::new(Mutex::new(ModuleState {
                include_change_pruned_actions: true,
                writer: Some(writer.clone()),
                nanos_to_millis: Some(Arc::new(
                    blaze_events::blaze_clock::create_nanos_to_millis_since_epoch_converter(
                        &*clock,
                    ),
                )),
                graph: Some(Arc::downgrade(&fake_graph)),
                ..Default::default()
            })),
            execution_started: Arc::new(AtomicBool::new(false)),
        };
        let start_millis = 1_700_000_000_000;

        let outputs1 = [artifact_input(&out1)];
        writer.enqueue_spawn(&spawn(
            "//foo1:foo1",
            &outputs1,
            vec![],
            &m,
            "local",
            start_millis,
            "out1",
        ));
        // spawnOut2 is change pruned.
        subscriber.post(Arc::new(blaze_sky_exec::events::ActionChangePrunedEvent {
            action_lookup_data: blaze_actions::ActionLookupData::create(
                blaze_actions::ActionLookupKeyRef::new(COVERAGE_REPORT_KEY),
                0,
            ),
            finish_time_nanos: start_millis * 1_000_000,
        }));
        let outputs3 = [artifact_input(&out3)];
        writer.enqueue_spawn(&spawn(
            "//foo3:foo3",
            &outputs3,
            vec![artifact_input(&out2)],
            &m,
            "local",
            start_millis,
            "out3",
        ));
        writer.shutdown(None).expect("not interrupted");

        let nodes = parse(&buffer);
        assert_eq!(nodes.len(), 3);

        assert_eq!(nodes[0].target_label, "//foo1:foo1");
        assert_eq!(nodes[0].index, 0);
        assert!(nodes[0].dependent_index.is_empty());

        assert_eq!(nodes[1].target_label, "//null/action:owner");
        assert_eq!(nodes[1].dependent_index, vec![nodes[0].index]);

        assert_eq!(nodes[2].target_label, "//foo3:foo3");
        assert_eq!(nodes[2].dependent_index, vec![nodes[1].index]);
    }

    /// The output streams of `FailingOutputStreamFactory`.
    struct FailingOutput {
        fail_close: bool,
    }
    impl Write for FailingOutput {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            if self.fail_close {
                Ok(b.len())
            } else {
                Err(io::Error::other("oh no!"))
            }
        }
        fn flush(&mut self) -> io::Result<()> {
            if self.fail_close {
                Err(io::Error::other("Simulated close failure"))
            } else {
                Ok(())
            }
        }
    }

    /// Regression test for b/218721483.
    // Java: src/test/java/com/google/devtools/build/lib/runtime/ExecutionGraphModuleTest.java:510 ExecutionGraphModuleTest.failureInOutputDoesNotHang
    #[test]
    fn failure_in_output_does_not_hang() {
        for fail_close in [true, false] {
            let writer = ActionDumpWriter::new(
                false,
                false,
                Box::new(FailingOutput { fail_close }),
                DependencyInfo::NONE,
                -1,
                DumpDestination::Test,
            );
            let outputs = [input("output/foo/out")];
            let m = metrics(ExecKind::Local, 1);
            writer.enqueue_spawn(&spawn("//foo:foo", &outputs, vec![], &m, "local", 0, "foo"));
            // buildComplete: returns (the writer thread drains the queue after a failure).
            writer.shutdown(None).expect("not interrupted");
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/runtime/ExecutionGraphModuleTest.java:568 ExecutionGraphModuleTest.shutDownWithoutStartTolerated
    #[test]
    fn shut_down_without_start_tolerated() {
        // Doesn't crash.
        let state = Arc::new(Mutex::new(ModuleState::default()));
        shutdown(&state, Some(&mut BuildToolLogCollection::new())).expect("not interrupted");
    }

    // Java: src/test/java/com/google/devtools/build/lib/runtime/ExecutionGraphModuleTest.java:576 ExecutionGraphModuleTest.testSpawnWithNullOwnerLabel
    #[test]
    fn test_spawn_with_null_owner_label() {
        let (writer, buffer) = start_logging(false, DependencyInfo::NONE, None);
        let outputs = [input("output/foo/out")];
        let m = metrics(ExecKind::Local, 1234);
        let mut node = spawn("//unused:label", &outputs, vec![], &m, "local", 0, "foo");
        node.owner_label = None;
        writer.enqueue_spawn(&node);
        writer.shutdown(None).expect("not interrupted");
        let nodes = parse(&buffer);
        assert_eq!(nodes.len(), 1);
        assert!(nodes[0].target_label.is_empty());
    }

    // Java: src/test/java/com/google/devtools/build/lib/runtime/ExecutionGraphModuleTest.java:633 ExecutionGraphModuleTest.spawnAndAction_withSameOutputs
    #[test]
    fn spawn_and_action_with_same_outputs() {
        let (writer, buffer) = start_logging(false, DependencyInfo::ALL, None);
        let out = input("output/foo/out");
        let m = metrics(ExecKind::Remote, 200);
        let mut node = spawn_builder_spawn(&out, vec![], &m, "remote", 100, "foo");
        node.description = "action 'progress message'";
        writer.enqueue_spawn(&node);
        writer.enqueue_action(&null_action(&out), 0, 0);
        writer.shutdown(None).expect("not interrupted");
        assert_eq!(
            parse(&buffer),
            vec![spawn_builder_node(0, 100, 200, "remote", "foo")]
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/runtime/ExecutionGraphModuleTest.java:671 ExecutionGraphModuleTest.spawnAndAction_withDifferentOutputs
    #[test]
    fn spawn_and_action_with_different_outputs() {
        let (writer, buffer) = start_logging(false, DependencyInfo::ALL, None);
        let out = input("output/foo/out");
        let m = metrics(ExecKind::Remote, 200);
        writer.enqueue_spawn(&spawn_builder_spawn(&out, vec![], &m, "remote", 100, "foo"));
        let action = null_action(&input("output/bar/out"));
        // The event's times (0, 0) through the module's nanos-to-millis converter.
        let start = 1_700_000_000_000;
        writer.enqueue_action(&action, start, start);
        writer.shutdown(None).expect("not interrupted");
        assert_eq!(
            parse(&buffer),
            vec![
                spawn_builder_node(0, 100, 200, "remote", "foo"),
                Node {
                    description: action.description.clone(),
                    target_label: "//null/action:owner".to_owned(),
                    mnemonic: "Null".to_owned(),
                    index: 1,
                    rule_class: "dummy-kind".to_owned(),
                    metrics: Some(Metrics {
                        start_timestamp_millis: start,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            ]
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/runtime/ExecutionGraphModuleTest.java:712 ExecutionGraphModuleTest.noSpawnAction_hasCorrectDuration
    #[test]
    fn no_spawn_action_has_correct_duration() {
        let (writer, buffer) = start_logging(false, DependencyInfo::ALL, None);
        let action = null_action(&input("output/foo/out"));
        // ActionCompletionEvent(1000000, 2000000, ...): one millisecond apart.
        let start = 1_700_000_000_000;
        writer.enqueue_action(&action, start, start + 1);
        writer.shutdown(None).expect("not interrupted");
        assert_eq!(
            parse(&buffer),
            vec![Node {
                description: action.description.clone(),
                target_label: "//null/action:owner".to_owned(),
                mnemonic: "Null".to_owned(),
                rule_class: "dummy-kind".to_owned(),
                metrics: Some(Metrics {
                    start_timestamp_millis: start,
                    duration_millis: 1,
                    process_millis: 1,
                    ..Default::default()
                }),
                ..Default::default()
            }]
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/runtime/ExecutionGraphModuleTest.java:734 ExecutionGraphModuleTest.multipleSpawnsWithSameOutput_recordsBothSpawnsWithRetry
    #[test]
    fn multiple_spawns_with_same_output_records_both_spawns_with_retry() {
        let (writer, buffer) = start_logging(false, DependencyInfo::ALL, None);
        let out = input("output/foo/out");
        let local = metrics(ExecKind::Local, 100);
        let remote = metrics(ExecKind::Remote, 200);
        writer.enqueue_spawn(&spawn_builder_spawn(
            &out,
            vec![],
            &local,
            "local",
            0,
            "foo1",
        ));
        writer.enqueue_spawn(&spawn_builder_spawn(
            &out,
            vec![],
            &remote,
            "remote",
            100,
            "foo2",
        ));
        writer.shutdown(None).expect("not interrupted");
        let mut second = spawn_builder_node(1, 100, 200, "remote", "foo2");
        second.retry_of = Some(0);
        assert_eq!(
            parse(&buffer),
            vec![spawn_builder_node(0, 0, 100, "local", "foo1"), second]
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/runtime/ExecutionGraphModuleTest.java:817 ExecutionGraphModuleTest.multipleSpawnsWithSameOutput_overlapping_recordsBothSpawnsWithoutRetry
    #[test]
    fn multiple_spawns_with_same_output_overlapping_records_both_spawns_without_retry() {
        for local_lock_free_output in [true, false] {
            let reports = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
            let reports_in = reports.clone();
            let (writer, buffer) = start_logging(
                local_lock_free_output,
                DependencyInfo::ALL,
                Some(Arc::new(move |e: &str| {
                    reports_in.lock().push(e.to_owned())
                })),
            );
            let out = input("output/foo/out");
            let local = metrics(ExecKind::Local, 100);
            let remote = metrics(ExecKind::Remote, 200);
            writer.enqueue_spawn(&spawn_builder_spawn(
                &out,
                vec![],
                &local,
                "local",
                0,
                "foo1",
            ));
            writer.enqueue_spawn(&spawn_builder_spawn(
                &out,
                vec![],
                &remote,
                "remote",
                10,
                "foo2",
            ));
            writer.shutdown(None).expect("not interrupted");
            assert_eq!(
                parse(&buffer),
                vec![
                    spawn_builder_node(0, 0, 100, "local", "foo1"),
                    spawn_builder_node(1, 10, 200, "remote", "foo2"),
                ]
            );
            let reports = reports.lock();
            if local_lock_free_output {
                assert!(reports.is_empty(), "{reports:?}");
            } else {
                assert_eq!(reports.len(), 1);
                assert!(
                    reports[0].contains(
                        "Multiple spawns produced 'output/foo/out' with overlapping execution \
                         time."
                    ),
                    "{}",
                    reports[0]
                );
            }
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/runtime/ExecutionGraphModuleTest.java:882 ExecutionGraphModuleTest.multipleSpawnsWithSameOutput_overlapping_ignoresSecondSpawnForDependencies
    #[test]
    fn multiple_spawns_with_same_output_overlapping_ignores_second_spawn_for_dependencies() {
        let (writer, buffer) = start_logging(true, DependencyInfo::ALL, None);
        let input_artifact = input("output/foo/input");
        let local = metrics(ExecKind::Local, 100);
        let remote = metrics(ExecKind::Remote, 200);
        let dependent = metrics(ExecKind::Remote, 300);
        writer.enqueue_spawn(&spawn_builder_spawn(
            &input_artifact,
            vec![],
            &local,
            "local",
            0,
            "foo1",
        ));
        writer.enqueue_spawn(&spawn_builder_spawn(
            &input_artifact,
            vec![],
            &remote,
            "remote",
            10,
            "foo2",
        ));
        writer.enqueue_spawn(&spawn_builder_spawn(
            &input("output/foo/output"),
            vec![input_artifact.clone()],
            &dependent,
            "remote",
            300,
            "foo3",
        ));
        writer.shutdown(None).expect("not interrupted");
        let mut third = spawn_builder_node(2, 300, 300, "remote", "foo3");
        third.dependent_index = vec![0];
        assert_eq!(
            parse(&buffer),
            vec![
                spawn_builder_node(0, 0, 100, "local", "foo1"),
                spawn_builder_node(1, 10, 200, "remote", "foo2"),
                third,
            ]
        );
    }
}

/// Blaze-only tests of the interruptible waits (the Java tests have no interrupted shutdown).
#[cfg(test)]
mod interruptible_wait_tests {
    use super::*;

    /// An interrupt of the joining thread ends the wait on a live thread and clears the status.
    #[test]
    fn blaze_only_join_of_a_live_thread_ends_on_interrupt() {
        let (release, wait) = mpsc::channel::<()>();
        let thread = std::thread::spawn(move || {
            let _ = wait.recv();
        });
        thread_interrupt::interrupt_current();
        assert_eq!(join_interruptibly(&thread), Err(InterruptedException));
        assert!(!thread_interrupt::is_current_interrupted());
        release.send(()).unwrap();
        thread.join().unwrap();
    }

    /// A thread that has ended is joined even when the joining thread is interrupted, and the
    /// status stays set.
    #[test]
    fn blaze_only_join_of_an_ended_thread_ignores_the_interrupt() {
        let thread = std::thread::spawn(|| {});
        while !thread.is_finished() {
            std::thread::yield_now();
        }
        thread_interrupt::interrupt_current();
        assert_eq!(join_interruptibly(&thread), Ok(()));
        assert!(thread_interrupt::interrupted());
        thread.join().unwrap();
    }

    /// An interrupt ends the wait for room in a full queue and clears the status.
    #[test]
    fn blaze_only_put_on_a_full_queue_ends_on_interrupt() {
        let (sender, _receiver) = mpsc::sync_channel::<QueueEntry>(1);
        sender.try_send(QueueEntry::InvocationCompleted).unwrap();
        thread_interrupt::interrupt_current();
        assert_eq!(
            put_interruptibly(&sender, QueueEntry::InvocationCompleted),
            Err(InterruptedException)
        );
        assert!(!thread_interrupt::is_current_interrupted());
    }
}
