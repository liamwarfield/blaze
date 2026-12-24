//! Ports of `AqueryOutputHandler.java` and `MonolithicOutputHandler.java`.

use blaze_protos::analysis;
use blaze_protos::json::JsonFormat;

/// Interface for the output handlers of aquery (`jsonproto`, `proto`, `textproto`,
/// `streamed_proto`).
///
/// The `output*` methods take `&self`: the streamed handlers are called by aquery's parallel
/// tasks (`ActionGraphProtoOutputFormatterCallback.processOutputInParallel`), each through the
/// shared `ActionGraphDump`. `close` takes `&self` too: the dump holds the handler through a
/// shared handle, and the handlers keep their state under a lock.
// Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/AqueryOutputHandler.java:27 AqueryOutputHandler
pub trait AqueryOutputHandler {
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/AqueryOutputHandler.java:61 AqueryOutputHandler.outputArtifact
    fn output_artifact(&self, message: analysis::Artifact);
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/AqueryOutputHandler.java:63 AqueryOutputHandler.outputAction
    fn output_action(&self, message: analysis::Action);
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/AqueryOutputHandler.java:65 AqueryOutputHandler.outputTarget
    fn output_target(&self, message: analysis::Target);
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/AqueryOutputHandler.java:67 AqueryOutputHandler.outputDepSetOfFiles
    fn output_dep_set_of_files(&self, message: analysis::DepSetOfFiles);
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/AqueryOutputHandler.java:69 AqueryOutputHandler.outputConfiguration
    fn output_configuration(&self, message: analysis::Configuration);
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/AqueryOutputHandler.java:71 AqueryOutputHandler.outputAspectDescriptor
    fn output_aspect_descriptor(&self, message: analysis::AspectDescriptor);
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/AqueryOutputHandler.java:73 AqueryOutputHandler.outputRuleClass
    fn output_rule_class(&self, message: analysis::RuleClass);
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/AqueryOutputHandler.java:75 AqueryOutputHandler.outputPathFragment
    fn output_path_fragment(&self, message: analysis::PathFragment);
    /// Writes the output (for monolithic handlers) and closes it.
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/AqueryOutputHandler.java:78 AqueryOutputHandler.close
    fn close(&self) -> std::io::Result<()>;
}

/// The output format names.
// Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/AqueryOutputHandler.java:29 AqueryOutputHandler.OutputType
#[allow(non_camel_case_types, clippy::upper_case_acronyms)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputType {
    BINARY,
    DELIMITED_BINARY,
    TEXT,
    JSON,
}

// PORT: skipped, the format name of each variant is `format_name`'s match: AqueryOutputHandler.OutputType.<init>
impl OutputType {
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/AqueryOutputHandler.java:41 AqueryOutputHandler.OutputType.formatName
    pub fn format_name(self) -> &'static str {
        match self {
            OutputType::BINARY => "proto",
            OutputType::DELIMITED_BINARY => "streamed_proto",
            OutputType::TEXT => "textproto",
            OutputType::JSON => "jsonproto",
        }
    }

    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/AqueryOutputHandler.java:45 AqueryOutputHandler.OutputType.fromString
    /// The error is the message of Java's `InvalidAqueryOutputFormatException`.
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/InvalidAqueryOutputFormatException.java:19 InvalidAqueryOutputFormatException.<init>
    pub fn from_string(string: &str) -> Result<OutputType, String> {
        match string {
            "proto" => Ok(OutputType::BINARY),
            "streamed_proto" => Ok(OutputType::DELIMITED_BINARY),
            "textproto" => Ok(OutputType::TEXT),
            "jsonproto" => Ok(OutputType::JSON),
            _ => Err(format!("Invalid aquery output format: {string}")),
        }
    }
}

/// Collects everything into one `ActionGraphContainer` and prints it on close.
// Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/MonolithicOutputHandler.java:30 MonolithicOutputHandler
pub struct MonolithicOutputHandler<W: std::io::Write> {
    // PORT: Java's builder is unsynchronized; jsonproto runs the dump on one thread
    // (ActionGraphProtoOutputFormatterCallback.java:117), and the mutex only gives the `&self`
    // output methods their place to write.
    action_graph_container: std::sync::Mutex<analysis::ActionGraphContainer>,
    /// PORT: under a mutex so that `close` can write through `&self`; only `close` writes.
    print_stream: std::sync::Mutex<W>,
}

impl<W: std::io::Write> MonolithicOutputHandler<W> {
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/MonolithicOutputHandler.java:36 MonolithicOutputHandler.<init>
    pub fn new(print_stream: W) -> Self {
        MonolithicOutputHandler {
            action_graph_container: std::sync::Mutex::new(analysis::ActionGraphContainer::default()),
            print_stream: std::sync::Mutex::new(print_stream),
        }
    }

    /// The container, locked. The guard must not be held across a call of an `output*` method
    /// or `close`, which lock it again.
    pub fn container(&self) -> std::sync::MutexGuard<'_, analysis::ActionGraphContainer> {
        self.container_lock()
    }

    fn container_lock(&self) -> std::sync::MutexGuard<'_, analysis::ActionGraphContainer> {
        self.action_graph_container
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    pub fn into_inner(self) -> W {
        self.print_stream
            .into_inner()
            .unwrap_or_else(|e| e.into_inner())
    }
}

impl<W: std::io::Write> AqueryOutputHandler for MonolithicOutputHandler<W> {
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/MonolithicOutputHandler.java:40 MonolithicOutputHandler.outputArtifact
    fn output_artifact(&self, message: analysis::Artifact) {
        self.container_lock().artifacts.push(message);
    }
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/MonolithicOutputHandler.java:45 MonolithicOutputHandler.outputAction
    fn output_action(&self, message: analysis::Action) {
        self.container_lock().actions.push(message);
    }
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/MonolithicOutputHandler.java:50 MonolithicOutputHandler.outputTarget
    fn output_target(&self, message: analysis::Target) {
        self.container_lock().targets.push(message);
    }
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/MonolithicOutputHandler.java:55 MonolithicOutputHandler.outputDepSetOfFiles
    fn output_dep_set_of_files(&self, message: analysis::DepSetOfFiles) {
        self.container_lock().dep_set_of_files.push(message);
    }
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/MonolithicOutputHandler.java:60 MonolithicOutputHandler.outputConfiguration
    fn output_configuration(&self, message: analysis::Configuration) {
        self.container_lock().configuration.push(message);
    }
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/MonolithicOutputHandler.java:65 MonolithicOutputHandler.outputAspectDescriptor
    fn output_aspect_descriptor(&self, message: analysis::AspectDescriptor) {
        self.container_lock().aspect_descriptors.push(message);
    }
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/MonolithicOutputHandler.java:70 MonolithicOutputHandler.outputRuleClass
    fn output_rule_class(&self, message: analysis::RuleClass) {
        self.container_lock().rule_classes.push(message);
    }
    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/MonolithicOutputHandler.java:75 MonolithicOutputHandler.outputPathFragment
    fn output_path_fragment(&self, message: analysis::PathFragment) {
        self.container_lock().path_fragments.push(message);
    }

    // Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/MonolithicOutputHandler.java:80 MonolithicOutputHandler.close
    fn close(&self) -> std::io::Result<()> {
        let json = JsonFormat::printer()
            .print(&*self.container_lock())
            .map_err(|e| std::io::Error::other(e.get_message().to_string()))?;
        // printStream.println() after jsonPrinter.appendTo.
        // Java: the `PrintStream` of `AqueryThreadsafeCallback` (`new PrintStream(out)`) encodes
        // with the default charset, ISO-8859-1 (`blaze.cc:431` `-Dfile.encoding`), so the
        // internal strings of the messages come out as their bytes, one per char.
        let mut print_stream = self.print_stream.lock().unwrap_or_else(|e| e.into_inner());
        // PORT: Java's `PrintStream` is made without autoflush (AqueryThreadsafeCallback.java:38,
        // AqueryProcessor.java:83-86, BuildTool.java:750 and :815; JDK PrintStream.java:137). Its
        // print methods keep an IOException in the stream's error flag instead of throwing it,
        // and flush the wrapped stream only with autoflush (JDK PrintStream.java:660-678,
        // :703-720). No reader of that flag is on the aquery path (`checkError` is called only
        // by MaxrankOutputFormatter.java:113 and MinrankOutputFormatter.java:122), so a failed
        // write is dropped here and the stream is not flushed: the callers flush it. The flag
        // itself is not kept: nothing would read it. Java's print methods also set the thread's
        // interrupt flag on an InterruptedIOException; a Rust I/O error has no such kind (its
        // `Interrupted` is EINTR, which `write_all` retries), so that branch has no counterpart.
        let _ = print_stream.write_all(&blaze_util::string_encoding::latin1_encode_lossy(&json));
        let _ = print_stream.write_all(b"\n");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A stream whose every write and flush fails.
    struct FailingSink;

    impl std::io::Write for FailingSink {
        fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("sink refuses the write"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::Error::other("sink refuses the flush"))
        }
    }

    /// A stream that keeps what is written and counts its flushes.
    struct CountingSink {
        bytes: Vec<u8>,
        flushes: Arc<AtomicUsize>,
    }

    impl std::io::Write for CountingSink {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.bytes.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            self.flushes.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    fn artifact(id: u32) -> analysis::Artifact {
        analysis::Artifact {
            id,
            ..Default::default()
        }
    }

    // Not oracle-checked: the server's output reaches the client through gRPC, so no oracle run
    // gives a stream that fails at the server. Java's close prints through a PrintStream without
    // autoflush, which keeps the write error in its error flag and returns normally
    // (MonolithicOutputHandler.java:81-84, AqueryThreadsafeCallback.java:38).
    #[test]
    fn blaze_only_close_on_a_failing_stream_returns_normally() {
        let handler = MonolithicOutputHandler::new(FailingSink);
        handler.output_artifact(artifact(1));
        assert!(handler.close().is_ok());
    }

    // Not oracle-checked: a flush is not visible in an oracle record. Java's close prints the
    // container and a line separator and does not flush the stream
    // (MonolithicOutputHandler.java:81-84, a PrintStream without autoflush).
    #[test]
    fn blaze_only_close_prints_the_container_and_does_not_flush_the_stream() {
        let flushes = Arc::new(AtomicUsize::new(0));
        let handler = MonolithicOutputHandler::new(CountingSink {
            bytes: Vec::new(),
            flushes: flushes.clone(),
        });
        handler.output_artifact(artifact(1));
        handler.close().unwrap();
        assert_eq!(flushes.load(Ordering::SeqCst), 0);
        let bytes = handler.into_inner().bytes;
        assert!(
            bytes.ends_with(b"}\n"),
            "{:?}",
            String::from_utf8_lossy(&bytes)
        );
    }
}
