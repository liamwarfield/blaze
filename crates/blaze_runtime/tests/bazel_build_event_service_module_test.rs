//! Port of the transport-creation tests of
//! src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java
//! on the in-process multi-command fixture (`BuildIntegrationTestCase`).
//!
//! PORT: Java's `BepTransportLogger` reads `besModule.getBepTransports()` when the module's
//! `AnnounceBuildEventTransportsEvent` arrives; here the logger keeps the transports the event
//! carries, which are the module's (BuildEventServiceModule.java:414, :442). `isInstanceOf` of a
//! file transport class is its `name()`, which is the Java class name. `tmpFolder.newFile()` is a
//! new empty file in a temporary directory. The tests with `--bes_backend=does.not.exist:1234`
//! stay in blaze_runtime's bep.rs, ignored: Java opens a real gRPC channel to that host.

use std::sync::Arc;

use blaze_bep::buildeventstream::transport::BuildEventTransport;
use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_events::{EventBus, EventKind, Postable};
use blaze_runtime::commands::bep::AnnounceBuildEventTransportsEvent;
use parking_lot::Mutex;

/// `BepTransportLogger`: the transports of the last `AnnounceBuildEventTransportsEvent`.
// Java: src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java:166 BazelBuildEventServiceModuleTest.BepTransportLogger
#[derive(Default)]
struct BepTransportLogger {
    bep_transports: Mutex<Option<Vec<Arc<dyn BuildEventTransport>>>>,
}

impl EventBus for BepTransportLogger {
    // Java: src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java:169 BazelBuildEventServiceModuleTest.BepTransportLogger.transportsKnown
    fn post(&self, event: Arc<dyn Postable>) {
        let any: &dyn std::any::Any = event.as_ref();
        if let Some(event) = any.downcast_ref::<AnnounceBuildEventTransportsEvent>() {
            *self.bep_transports.lock() = Some(event.transports().to_vec());
        }
    }
}

struct Fixture {
    t: BuildIntegrationTestCase,
    logger: Arc<BepTransportLogger>,
    tmp_folder: tempfile::TempDir,
    next_file: usize,
}

impl Fixture {
    fn new() -> Fixture {
        Fixture {
            t: BuildIntegrationTestCase::new(),
            logger: Arc::new(BepTransportLogger::default()),
            tmp_folder: tempfile::tempdir().unwrap(),
            next_file: 0,
        }
    }

    /// `tmpFolder.newFile().getAbsolutePath()`.
    fn new_file(&mut self) -> String {
        self.next_file += 1;
        let path = self
            .tmp_folder
            .path()
            .join(format!("junit{}.tmp", self.next_file));
        std::fs::write(&path, b"").unwrap();
        path.to_str().unwrap().to_owned()
    }

    // Java: src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java:186 BazelBuildEventServiceModuleTest.runBuildWithOptions
    fn run_build_with_options(&mut self, options: &[&str]) {
        self.t.add_options(options);
        let logger: Arc<dyn EventBus> = self.logger.clone();
        self.t.register_subscriber(logger);
        self.t.build_target(&[]);
    }

    /// The names (Java: the classes) of `getBepTransports()`, in order.
    fn get_bep_transports(&self) -> Vec<String> {
        self.logger
            .bep_transports
            .lock()
            .as_ref()
            .expect("AnnounceBuildEventTransportsEvent was posted")
            .iter()
            .map(|transport| transport.name())
            .collect()
    }
}

// Java: src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java:233 BazelBuildEventServiceModuleTest.testCreatesStreamerForTextFormatFileTransport
#[test]
fn test_creates_streamer_for_text_format_file_transport() {
    let mut f = Fixture::new();
    let file = f.new_file();
    f.run_build_with_options(&[&format!("--build_event_text_file={file}")]);
    assert_eq!(f.get_bep_transports(), ["TextFormatFileTransport"]);
}

// Java: src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java:240 BazelBuildEventServiceModuleTest.testCreatesStreamerForBinaryFormatFileTransport
#[test]
fn test_creates_streamer_for_binary_format_file_transport() {
    let mut f = Fixture::new();
    let file = f.new_file();
    f.run_build_with_options(&[&format!("--build_event_binary_file={file}")]);
    assert_eq!(f.get_bep_transports(), ["BinaryFormatFileTransport"]);
}

// Java: src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java:247 BazelBuildEventServiceModuleTest.testCreatesStreamerForJsonFormatFileTransport
#[test]
fn test_creates_streamer_for_json_format_file_transport() {
    let mut f = Fixture::new();
    let file = f.new_file();
    f.run_build_with_options(&[&format!("--build_event_json_file={file}")]);
    assert_eq!(f.get_bep_transports(), ["JsonFormatFileTransport"]);
}

// Java: src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java:729 BazelBuildEventServiceModuleTest.testDoesNotCreatesStreamerWithoutTransports
#[test]
fn test_does_not_creates_streamer_without_transports() {
    let mut f = Fixture::new();
    f.run_build_with_options(&[]);
    assert!(f.get_bep_transports().is_empty());
}

// Java: src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java:583 BazelBuildEventServiceModuleTest.testAfterCommandStreamerIsClosedNoWarning
#[test]
fn test_after_command_streamer_is_closed_no_warning() {
    let mut f = Fixture::new();
    // PORT: Java's `buildTarget()` runs `BuildTool` directly (BlazeRuntimeWrapper.executeBuild),
    // so an empty target list gives no warning; the fixture dispatches `build`, whose
    // `BuildCommand.exec` warns "Usage: ..." for it (BuildCommand.java:80). The build here has
    // one target so that only the streamer's own warnings could show.
    f.t.write(
        "hello/BUILD",
        &["genrule(name = 'hello', outs = ['hello.out'], cmd = 'touch $@')"],
    );
    let file = f.new_file();
    f.t.add_options(&[&format!("--build_event_text_file={file}")]);
    let logger: Arc<dyn EventBus> = f.logger.clone();
    f.t.register_subscriber(logger);
    f.t.build_target(&["//hello:hello"]);
    assert_eq!(f.get_bep_transports().len(), 1);
    // afterBuildCommand(): the command's afterCommand, which closes the streamer, has run when
    // build_target returns.
    // events.assertNoWarningsOrErrors()
    let warnings_or_errors: Vec<String> =
        f.t.events()
            .iter()
            .filter(|e| matches!(e.get_kind(), EventKind::Warning | EventKind::Error))
            .map(|e| e.get_message().into_owned())
            .collect();
    assert!(warnings_or_errors.is_empty(), "{warnings_or_errors:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java:891 BazelBuildEventServiceModuleTest.commandLineEvents_includesFlagsFromFlagsets
#[test]
fn command_line_events_includes_flags_from_flagsets() {
    use blaze_protos::build_event_stream::{BuildEvent, build_event::Payload};
    use blaze_protos::command_line::command_line_section::SectionType;
    use prost::Message;

    let mut f = Fixture::new();
    f.t.write(
        "hello/BUILD",
        &["genrule(name = \"hello\", outs = [\"hello.out\"], cmd = \"touch $@\")"],
    );
    f.t.write(
        "flag/flag_def.bzl",
        &[
            "string_flag = rule(",
            "  implementation = lambda ctx: [],",
            "  build_setting = config.string(flag = True),",
            ")",
        ],
    );
    f.t.write(
        "flag/BUILD",
        &[
            "load(\":flag_def.bzl\", \"string_flag\")",
            "string_flag(",
            "  name = \"my_flag\",",
            "  build_setting_default = \"default_value\",",
            ")",
        ],
    );
    f.t.write_project_scl_definition(
        "test/project_proto.scl",
        /* also_write_build_file= */ true,
    );
    f.t.write(
        "hello/PROJECT.scl",
        &[
            "load(",
            "  \"//test:project_proto.scl\",",
            "  \"buildable_unit_pb2\",",
            "  \"project_pb2\",",
            ")",
            "project = project_pb2.Project.create(",
            "  enforcement_policy = \"warn\",",
            "  buildable_units = [",
            "      buildable_unit_pb2.BuildableUnit.create(",
            "          name = \"default_config\",",
            "          flags = [\"--define=foo=bar\", \"--//flag:my_flag=my_value\"],",
            "          is_default = True,",
            "      )",
            "  ],",
            ")",
        ],
    );
    let build_event_binary_file = f.new_file();
    f.t.add_options(&[
        "--enforce_project_configs",
        &format!("--build_event_binary_file={build_event_binary_file}"),
    ]);
    f.t.build_target(&["//hello:hello"]);

    let bytes = std::fs::read(&build_event_binary_file).unwrap();
    let mut buf: &[u8] = &bytes;
    let mut canonical_command_line_event = None;
    while !buf.is_empty() {
        let ev = BuildEvent::decode_length_delimited(&mut buf).unwrap();
        if let Some(Payload::StructuredCommandLine(command_line)) = &ev.payload
            && command_line.command_line_label == "canonical"
        {
            canonical_command_line_event = Some(command_line.clone());
        }
    }
    let canonical = canonical_command_line_event.expect("a canonical command line event");
    let sections: Vec<_> = canonical
        .sections
        .iter()
        .filter(|s| s.section_label == "command options")
        .collect();
    let Some(SectionType::OptionList(option_list)) = &sections[0].section_type else {
        panic!("not an option list: {:?}", sections[0]);
    };
    let options: Vec<&str> = option_list
        .option
        .iter()
        .map(|o| o.combined_form.as_str())
        .collect();
    assert!(options.contains(&"--define=foo=bar"), "{options:?}");
    assert!(
        options.contains(&"--//flag:my_flag=my_value"),
        "{options:?}"
    );
}
