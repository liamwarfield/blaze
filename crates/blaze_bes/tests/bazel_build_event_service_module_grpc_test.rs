//! Port of the gRPC-backend tests of
//! src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java
//! on the in-process build of `blaze_buildtool_testing` (`BuildIntegrationTestCase`).
//!
//! PORT: Java's backend `inprocess` is an in-process gRPC server running
//! `DelayingPublishBuildEventService`; here the service (tests/common) listens on `127.0.0.1:0`
//! and the tests pass `--bes_backend=grpc://127.0.0.1:<port>`. Java's `afterBuildCommand()`
//! (`runtimeWrapper.newCommand()`) runs the previous command's `afterCommand`, which the
//! in-process build has already run inside `build_target`, so it adds nothing here; Java keeps
//! the events at `newCommand`, so the events checked are the same. `isInstanceOf` of
//! `BuildEventServiceTransport` is its `name()`, "Build Event Service", which no other transport
//! has; the file transports' names are their Java class names.
//!
//! The file-transport tests of the same Java class run in
//! blaze_runtime/tests/bazel_build_event_service_module_test.rs; the closing and waiting tests on
//! a fake transport in blaze_runtime's `commands/bep.rs` (`bes_module_tests`).

mod common;

use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use blaze_bep::bep_module::{BuildEventFileType, BuildEventOutputStreamFactory};
use blaze_bep::buildeventstream::transport::BuildEventTransport;
use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_events::{Event, EventBus, EventCollector, EventHandler, EventKind, Postable};
use blaze_runtime::bazel_modules::BazelBuildEventServiceModule;
use blaze_runtime::commands::bep::AnnounceBuildEventTransportsEvent;
use blaze_runtime::module::{BlazeModule, OptionsSupplier};
use common::DelayingPublishBuildEventService;
use parking_lot::Mutex;
use tonic::Code;

/// `BuildEventServiceModule.RUNS_PER_TEST_LIMIT`.
const RUNS_PER_TEST_LIMIT: i32 = blaze_bes::module::RUNS_PER_TEST_LIMIT;

/// `BuildEventServiceTransport.name()`.
const BES_TRANSPORT: &str = "Build Event Service";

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
    build_event_service: DelayingPublishBuildEventService,
    /// `events`: what the test's collector kept of the last command.
    events: Arc<Mutex<Vec<Event>>>,
    /// `--bes_backend=` for Java's `inprocess`.
    inprocess: String,
    tmp_folder: tempfile::TempDir,
    next_file: usize,
}

impl Fixture {
    /// The fixture and `setUp()`: the fake service is started.
    // Java: src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java:214 BazelBuildEventServiceModuleTest.setUp
    fn new() -> Fixture {
        let t = BuildIntegrationTestCase::new();
        // `events` (BuildIntegrationTestCase.java:207: ERRORS_WARNINGS_AND_INFO). Java attaches
        // its collector to each command's reporter twice: in BlazeRuntimeWrapper's module and in
        // the test's own module (`events.initExternal(env.getReporter())` both times), and the
        // reporter keeps both, so every event is collected twice; the in-order checks below rely
        // on that ("Found 0 targets" twice).
        // PORT: the fixture's collector is attached once and is not reachable from here, so the
        // test keeps a collector of its own, attached twice, and clears it before each command as
        // BlazeRuntimeWrapper.beforeCommand clears `events`.
        // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BlazeRuntimeWrapper.java:136 BlazeRuntimeWrapper.<init>
        // Java: src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java:126 BazelBuildEventServiceModuleTest.getRuntimeBuilder
        let events: Arc<Mutex<Vec<Event>>> = Arc::default();
        let collector: Arc<dyn EventHandler> = Arc::new(EventCollector::with_collection(
            EventKind::ERRORS_WARNINGS_AND_INFO,
            events.clone(),
        ));
        {
            let events = events.clone();
            t.on_before_command(move |env| {
                events.lock().clear();
                env.get_reporter().add_handler(collector.clone());
                env.get_reporter().add_handler(collector.clone());
            });
        }
        let build_event_service = DelayingPublishBuildEventService::default();
        let addr = build_event_service.start();
        Fixture {
            t,
            logger: Arc::new(BepTransportLogger::default()),
            build_event_service,
            events,
            inprocess: format!("--bes_backend=grpc://{addr}"),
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
    fn run_build_with_options(&mut self, options: &[&str]) -> i32 {
        self.run_build_with_options_for_targets(options, &[])
    }

    /// [`Self::run_build_with_options`] building `targets` (see
    /// `test_after_command_build_event_file_wait_for_upload_complete`).
    fn run_build_with_options_for_targets(&mut self, options: &[&str], targets: &[&str]) -> i32 {
        self.t.add_options(options);
        let logger: Arc<dyn EventBus> = self.logger.clone();
        self.t.register_subscriber(logger);
        self.t
            .build_target(targets)
            .get_exit_code()
            .get_numeric_exit_code()
    }

    /// `getBepTransports()`.
    fn get_bep_transports(&self) -> Vec<Arc<dyn BuildEventTransport>> {
        self.logger
            .bep_transports
            .lock()
            .clone()
            .expect("AnnounceBuildEventTransportsEvent was posted")
    }

    fn get_bep_transport_names(&self) -> Vec<String> {
        self.get_bep_transports()
            .iter()
            .map(|transport| transport.name())
            .collect()
    }

    fn events(&self) -> Vec<Event> {
        self.events.lock().clone()
    }

    /// `events.assertContainsError(expectedMessage)`: an ERROR event whose `toString()` contains
    /// it.
    // Java: src/test/java/com/google/devtools/build/lib/events/util/EventCollectionApparatus.java:181 EventCollectionApparatus.assertContainsError
    // Java: src/test/java/com/google/devtools/build/lib/testutil/MoreAsserts.java:286 MoreAsserts.assertContainsEvent
    fn assert_contains_error(&self, expected_message: &str) {
        let events = self.events();
        if !events
            .iter()
            .any(|e| e.get_kind() == EventKind::Error && e.to_string().contains(expected_message))
        {
            panic!(
                "Event '{expected_message}' not found; found these though:{}",
                events_to_string(&events)
            );
        }
    }

    /// `events.assertContainsError(expectedPattern)`: an ERROR event whose `toString()` the
    /// pattern finds.
    // Java: src/test/java/com/google/devtools/build/lib/events/util/EventCollectionApparatus.java:190 EventCollectionApparatus.assertContainsError
    // Java: src/test/java/com/google/devtools/build/lib/testutil/MoreAsserts.java:319 MoreAsserts.assertContainsEvent
    fn assert_contains_error_pattern(&self, expected_pattern: &str) {
        let pattern = regex::Regex::new(expected_pattern).unwrap();
        let events = self.events();
        if !events
            .iter()
            .any(|e| pattern.is_match(&e.to_string()) && e.get_kind() == EventKind::Error)
        {
            panic!(
                "Event matching '{expected_pattern}' not found; found these though: {}",
                events_to_string(&events)
            );
        }
    }

    /// `events.assertNoWarningsOrErrors()`: no WARNING and no ERROR event.
    // Java: src/test/java/com/google/devtools/build/lib/events/util/EventCollectionApparatus.java:158 EventCollectionApparatus.assertNoWarningsOrErrors
    // Java: src/test/java/com/google/devtools/build/lib/testutil/MoreAsserts.java:239 MoreAsserts.assertNoEvents
    fn assert_no_warnings_or_errors(&self) {
        let events = self.events();
        let warnings: Vec<Event> = events
            .iter()
            .filter(|e| e.get_kind() == EventKind::Warning)
            .cloned()
            .collect();
        assert_eq!(events_to_string(&warnings), "");
        let errors: Vec<Event> = events
            .iter()
            .filter(|e| e.get_kind() == EventKind::Error)
            .cloned()
            .collect();
        assert_eq!(events_to_string(&errors), "");
    }

    /// `events.assertContainsEventsInOrder(expectedMessages)`: each message is contained in an
    /// event's message, in order, with other events between allowed.
    // Java: src/test/java/com/google/devtools/build/lib/events/util/EventCollectionApparatus.java:223 EventCollectionApparatus.assertContainsEventsInOrder
    // Java: src/test/java/com/google/devtools/build/lib/testutil/MoreAsserts.java:431 MoreAsserts.assertContainsEventsInOrder
    fn assert_contains_events_in_order(&self, expected_messages: &[&str]) {
        let events = self.events();
        let mut iter = events.iter();
        for expected in expected_messages {
            if !iter.any(|e| e.get_message().contains(expected)) {
                panic!(
                    "Event '{expected}' not found in proper order; found these though:{}",
                    events_to_string(&events)
                );
            }
        }
    }
}

/// The failure messages' list of events. PORT: Java leaves out messages starting with
/// `TestConstants.IGNORED_MESSAGE_PREFIXES`; this list only goes into a failing test's message.
// Java: src/test/java/com/google/devtools/build/lib/testutil/MoreAsserts.java:380 MoreAsserts.eventsToString
fn events_to_string(events: &[Event]) -> String {
    events.iter().map(|e| format!("\n{e}")).collect()
}

/// The backend of Java's tests with `--bes_backend=does.not.exist:1234`.
///
/// PORT: Java's backend is the unresolvable name `does.not.exist:1234`; Blaze's test uses a
/// 127.0.0.1 port that was bound and released, because no test may make a DNS lookup; both give
/// an unavailable channel (root, 2026-12-23). The listener is closed just before the command.
fn unavailable_backend() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("address").port();
    drop(listener);
    format!("--bes_backend=grpc://127.0.0.1:{port}")
}

// Java: src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java:253 BazelBuildEventServiceModuleTest.testCreatesStreamerForBesTransport
#[test]
fn test_creates_streamer_for_bes_transport() {
    let mut f = Fixture::new();
    // PORT: does.not.exist:1234, see `unavailable_backend`.
    let backend = unavailable_backend();
    f.run_build_with_options(&[&backend]);
    assert_eq!(f.get_bep_transport_names(), [BES_TRANSPORT]);
}

// Java: src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java:262 BazelBuildEventServiceModuleTest.testRetryCount
#[test]
fn test_retry_count() {
    let mut f = Fixture::new();
    // PORT: does.not.exist:1234, see `unavailable_backend`.
    let backend = unavailable_backend();
    f.run_build_with_options(&[&backend, "--experimental_build_event_upload_max_retries=3"]);
    // afterBuildCommand(): already run by the build.

    f.assert_contains_error("The Build Event Protocol upload failed: All 3 retry attempts failed");
}

/// The test's connectivity module: every service has no credentials.
// Java: src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java:272 BazelBuildEventServiceModuleTest.testConnectivityFailureDisablesBesStreaming
struct FailingConnectivityStatusProvider;

impl blaze_network::ConnectivityStatusProvider for FailingConnectivityStatusProvider {
    // Java: src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java:275 BazelBuildEventServiceModuleTest.testConnectivityFailureDisablesBesStreaming
    fn get_status(&self, _service: &str) -> blaze_network::ConnectivityStatus {
        blaze_network::ConnectivityStatus::new(
            blaze_network::Status::NoCredentials,
            "forced connectivity failure",
        )
    }
}

impl OptionsSupplier for FailingConnectivityStatusProvider {}

impl BlazeModule for FailingConnectivityStatusProvider {
    fn name(&self) -> &'static str {
        "FailingConnectivityStatusProvider"
    }

    fn as_connectivity_status_provider(
        &self,
    ) -> Option<&dyn blaze_network::ConnectivityStatusProvider> {
        Some(self)
    }
}

// Java: src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java:271 BazelBuildEventServiceModuleTest.testConnectivityFailureDisablesBesStreaming
#[test]
fn test_connectivity_failure_disables_bes_streaming() {
    let mut f = Fixture::new();
    f.t.set_connectivity_module(Arc::new(FailingConnectivityStatusProvider));
    f.t.reinitialize_and_preserve_options();
    // PORT: does.not.exist:1234, see `unavailable_backend`.
    let backend = unavailable_backend();
    f.t.add_options(&[&backend]);
    f.t.add_options(&["--spawn_strategy=standalone"]);
    f.run_build_with_options(&[]);
    assert!(f.get_bep_transports().is_empty());
}

// Java: src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java:290 BazelBuildEventServiceModuleTest.testCreatesStreamerForGrpcBesResultsUrl
#[test]
fn test_creates_streamer_for_grpc_bes_results_url() {
    let mut f = Fixture::new();
    let inprocess = f.inprocess.clone();
    f.run_build_with_options(&[
        &inprocess,
        "--bes_upload_mode=FULLY_ASYNC",
        "--bes_results_url=http://results-ui/",
    ]);

    assert_eq!(f.get_bep_transport_names(), [BES_TRANSPORT]);
}

// Java: src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java:301 BazelBuildEventServiceModuleTest.testCreatesStreamerForGrpcRunsPerTestTooHighDisablesStreaming
#[test]
fn test_creates_streamer_for_grpc_runs_per_test_too_high_disables_streaming() {
    let mut f = Fixture::new();
    let inprocess = f.inprocess.clone();
    // assertThrows(AbruptExitException.class, ...).getExitCode(): the command's exit code.
    let exit_code = f.run_build_with_options(&[
        &inprocess,
        &format!("--runs_per_test={}", RUNS_PER_TEST_LIMIT + 1),
    ]);
    assert_eq!(
        exit_code,
        blaze_util::ExitCode::COMMAND_LINE_ERROR.get_numeric_exit_code()
    );
    assert!(f.get_bep_transports().is_empty());
    f.assert_contains_error("The value of --runs_per_test");
}

// Java: src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java:314 BazelBuildEventServiceModuleTest.testBeforeCommandGrpcReportsBesResultsUrl
#[test]
fn test_before_command_grpc_reports_bes_results_url() {
    let mut f = Fixture::new();
    let inprocess = f.inprocess.clone();
    f.run_build_with_options(&[
        "--color=no", // disable ANSI color sequences
        &inprocess,
        "--bes_upload_mode=FULLY_ASYNC",
        "--bes_results_url=http://results-ui/",
    ]);
    f.assert_contains_events_in_order(&[
        "Streaming build results to: http://results-ui/",
        "Found 0 targets",
        "Found 0 targets",
    ]);
}

// Java: src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java:325 BazelBuildEventServiceModuleTest.testAfterCommandGrpcReportsBesResultsUrl
#[test]
fn test_after_command_grpc_reports_bes_results_url() {
    let mut f = Fixture::new();
    let inprocess = f.inprocess.clone();
    f.run_build_with_options(&[
        "--color=no", // disable ANSI color sequences
        &inprocess,
        "--bes_upload_mode=FULLY_ASYNC",
        "--bes_results_url=http://results-ui/",
    ]);
    // afterBuildCommand(): already run by the build.

    f.assert_contains_events_in_order(&[
        "Streaming build results to: http://results-ui/",
        "Found 0 targets",
        "Found 0 targets",
        "Streaming build results to: http://results-ui/",
        "Streaming build results to: http://results-ui/",
    ]);
}

// Java: src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java:591 BazelBuildEventServiceModuleTest.testAfterCommand_waitForUploadComplete_retryableErrorEarlyInStream
#[test]
fn test_after_command_wait_for_upload_complete_retryable_error_early_in_stream() {
    let mut f = Fixture::new();
    let num_retries = 3;
    f.build_event_service
        .set_error_message_and_code("Boom8", Code::Unavailable);
    f.build_event_service.set_error_early_in_stream(true);
    let inprocess = f.inprocess.clone();
    f.run_build_with_options(&[
        &inprocess,
        "--bes_upload_mode=WAIT_FOR_UPLOAD_COMPLETE",
        &format!("--build_event_upload_max_retries={num_retries}"),
    ]);
    // afterBuildCommand(): already run by the build.
    f.assert_contains_error_pattern(
        "The Build Event Protocol upload failed: Not retrying publishBuildEvents, no more \
         attempts left.*Boom8",
    );
    assert_eq!(
        f.build_event_service.get_requests_received_count(),
        num_retries + 1
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java:609 BazelBuildEventServiceModuleTest.testAfterCommand_waitForUploadComplete_permissionDeniedErrorEarlyInStream
#[test]
fn test_after_command_wait_for_upload_complete_permission_denied_error_early_in_stream() {
    let mut f = Fixture::new();
    let num_retries = 3;
    f.build_event_service
        .set_error_message_and_code("Boom15", Code::PermissionDenied);
    f.build_event_service.set_error_early_in_stream(true);
    let inprocess = f.inprocess.clone();
    f.run_build_with_options(&[
        &inprocess,
        "--bes_upload_mode=WAIT_FOR_UPLOAD_COMPLETE",
        &format!("--build_event_upload_max_retries={num_retries}"),
    ]);
    // afterBuildCommand(): already run by the build.
    f.assert_contains_error_pattern(
        "The Build Event Protocol upload failed: Not retrying publishBuildEvents.*Boom15",
    );
    assert_eq!(f.build_event_service.get_requests_received_count(), 1);
}

// Java: src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java:626 BazelBuildEventServiceModuleTest.testAfterCommand_waitForUploadComplete_invalidArgumentErrorEarlyInStream
#[test]
fn test_after_command_wait_for_upload_complete_invalid_argument_error_early_in_stream() {
    let mut f = Fixture::new();
    let num_retries = 3;
    f.build_event_service
        .set_error_message_and_code("Boom15", Code::InvalidArgument);
    f.build_event_service.set_error_early_in_stream(true);
    let inprocess = f.inprocess.clone();
    f.run_build_with_options(&[
        &inprocess,
        "--bes_upload_mode=WAIT_FOR_UPLOAD_COMPLETE",
        &format!("--build_event_upload_max_retries={num_retries}"),
    ]);
    // afterBuildCommand(): already run by the build.
    f.assert_contains_error_pattern(
        "The Build Event Protocol upload failed: Not retrying publishBuildEvents.*Boom15",
    );
    assert_eq!(f.build_event_service.get_requests_received_count(), 1);
}

// Java: src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java:696 BazelBuildEventServiceModuleTest.testCreatesStreamerForAllTransports
#[test]
fn test_creates_streamer_for_all_transports() {
    let mut f = Fixture::new();
    let text = f.new_file();
    let binary = f.new_file();
    let json = f.new_file();
    // PORT: does.not.exist:1234, see `unavailable_backend`.
    let backend = unavailable_backend();
    f.run_build_with_options(&[
        &format!("--build_event_text_file={text}"),
        &format!("--build_event_binary_file={binary}"),
        &format!("--build_event_json_file={json}"),
        &backend,
    ]);

    assert_eq!(
        f.get_bep_transport_names(),
        [
            "TextFormatFileTransport",
            "BinaryFormatFileTransport",
            "JsonFormatFileTransport",
            BES_TRANSPORT,
        ]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java:711 BazelBuildEventServiceModuleTest.testUploaderSharing
#[test]
fn test_uploader_sharing() {
    let mut f = Fixture::new();
    let text = f.new_file();
    let binary = f.new_file();
    let json = f.new_file();
    // PORT: does.not.exist:1234, see `unavailable_backend`.
    let backend = unavailable_backend();
    f.run_build_with_options(&[
        &format!("--build_event_text_file={text}"),
        &format!("--build_event_binary_file={binary}"),
        &format!("--build_event_json_file={json}"),
        &backend,
    ]);

    let transports = f.get_bep_transports();
    assert_eq!(transports.len(), 4);

    // isSameInstanceAs: the same allocation.
    let uploader = transports[0].get_uploader().expect("an uploader");
    for transport in &transports {
        let other = transport.get_uploader().expect("an uploader");
        assert!(
            std::ptr::addr_eq(Arc::as_ptr(&uploader), Arc::as_ptr(&other)),
            "{} has another uploader",
            transport.name()
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java:477 BazelBuildEventServiceModuleTest.getBuildEventFileFlag
fn get_build_event_file_flag(build_event_file_type: BuildEventFileType, file_path: &str) -> String {
    match build_event_file_type {
        BuildEventFileType::TEXT => format!("--build_event_text_file={file_path}"),
        BuildEventFileType::JSON => format!("--build_event_json_file={file_path}"),
        BuildEventFileType::BINARY => format!("--build_event_binary_file={file_path}"),
    }
}

// Java: src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java:486 BazelBuildEventServiceModuleTest.getBuildEventFileUploadModeFlag
fn get_build_event_file_upload_mode_flag(
    build_event_file_type: BuildEventFileType,
    mode: &str,
) -> String {
    match build_event_file_type {
        BuildEventFileType::TEXT => format!("--build_event_text_file_upload_mode={mode}"),
        BuildEventFileType::JSON => format!("--build_event_json_file_upload_mode={mode}"),
        BuildEventFileType::BINARY => format!("--build_event_binary_file_upload_mode={mode}"),
    }
}

/// `DelayingCloseBufferedOutputStream`: a buffered file stream whose close sleeps `delay` before
/// it closes; `closed` is set when the close is done (`isClosed()`).
///
/// PORT: a Rust stream is closed by dropping it, so Java's `close()` is `Drop`.
// Java: src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java:964 BazelBuildEventServiceModuleTest.DelayingCloseBufferedOutputStream
struct DelayingCloseBufferedOutputStream {
    out: Option<std::io::BufWriter<std::fs::File>>,
    delay: Duration,
    closed: Arc<AtomicBool>,
}

impl Write for DelayingCloseBufferedOutputStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.out.as_mut().expect("open").write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.out.as_mut().expect("open").flush()
    }
}

impl Drop for DelayingCloseBufferedOutputStream {
    // Java: src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java:975 BazelBuildEventServiceModuleTest.DelayingCloseBufferedOutputStream.close
    fn drop(&mut self) {
        std::thread::sleep(self.delay);
        if let Some(mut out) = self.out.take() {
            let _ = out.flush();
        }
        self.closed.store(true, Ordering::SeqCst);
    }
}

/// The test's factory: each file is a [`DelayingCloseBufferedOutputStream`] with a one-second
/// close; `out_ref` keeps the `closed` flag of the last one (`outRef.set(out)`).
// Java: src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java:499 BazelBuildEventServiceModuleTest.testAfterCommand_buildEventFile_waitForUploadComplete
struct DelayingCloseOutputStreamFactory {
    out_ref: Arc<Mutex<Option<Arc<AtomicBool>>>>,
}

impl BuildEventOutputStreamFactory for DelayingCloseOutputStreamFactory {
    fn create(
        &self,
        _event_file_type: BuildEventFileType,
        file_path: &str,
    ) -> std::io::Result<Box<dyn Write + Send>> {
        let out = DelayingCloseBufferedOutputStream {
            out: Some(std::io::BufWriter::new(std::fs::File::create(file_path)?)),
            delay: Duration::from_secs(1),
            closed: Arc::default(),
        };
        *self.out_ref.lock() = Some(out.closed.clone());
        Ok(Box::new(out))
    }
}

// Java: src/test/java/com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModuleTest.java:496 BazelBuildEventServiceModuleTest.testAfterCommand_buildEventFile_waitForUploadComplete
#[test]
fn test_after_command_build_event_file_wait_for_upload_complete() {
    // @TestParameter BuildEventFileType: one case per value, in declaration order, each on a
    // fixture of its own.
    for build_event_file_type in [
        BuildEventFileType::TEXT,
        BuildEventFileType::JSON,
        BuildEventFileType::BINARY,
    ] {
        after_command_build_event_file_wait_for_upload_complete(build_event_file_type);
    }
}

fn after_command_build_event_file_wait_for_upload_complete(
    build_event_file_type: BuildEventFileType,
) {
    let mut f = Fixture::new();
    let out_ref: Arc<Mutex<Option<Arc<AtomicBool>>>> = Arc::default();
    // buildEventOutputStreamFactory = ...; runBuildWithOptions sets it on the module.
    f.t.get_runtime()
        .get_blaze_module::<BazelBuildEventServiceModule>()
        .expect("BazelBuildEventServiceModule")
        .set_build_event_output_stream_factory(Some(Arc::new(DelayingCloseOutputStreamFactory {
            out_ref: out_ref.clone(),
        })));
    f.build_event_service
        .set_delay_before_closing_stream(Duration::from_secs(10));
    let file = f.new_file();

    // PORT: Java's `buildTarget()` runs `BuildTool` directly (BlazeRuntimeWrapper.executeBuild),
    // so an empty target list gives no warning; the fixture dispatches `build`, whose
    // `BuildCommand.exec` warns "Usage: ..." for it (BuildCommand.java:80). The build here has
    // one target so that only the upload's own warnings could show, as
    // blaze_runtime/tests/bazel_build_event_service_module_test.rs does.
    f.t.write(
        "hello/BUILD",
        &["genrule(name = 'hello', outs = ['hello.out'], cmd = 'touch $@')"],
    );
    let inprocess = f.inprocess.clone();
    f.run_build_with_options_for_targets(
        &[
            &inprocess,
            "--bes_upload_mode=FULLY_ASYNC",
            "--bes_timeout=1s",
            &get_build_event_file_flag(build_event_file_type, &file),
            &get_build_event_file_upload_mode_flag(
                build_event_file_type,
                "wait_for_upload_complete",
            ),
        ],
        &["//hello:hello"],
    );
    // afterBuildCommand(): already run by the build.

    assert!(
        out_ref
            .lock()
            .as_ref()
            .expect("the factory opened the build event file")
            .load(Ordering::SeqCst),
        "{build_event_file_type:?}: the build event file is not closed"
    );
    // Expect Bazel doesn't wait for uploading to bes_backend, otherwise there will be a timeout
    // error.
    f.assert_no_warnings_or_errors();
}
