//! The crash form of `BuildTool.stopRequest` in the build command. A crash in the body of
//! `BuildTool.processRequest` is kept by its `catch (Throwable throwable)` block, and the `finally`
//! block still runs `stopRequest(result, crash, detailedExitCode)` (BuildTool.java:1002-1015):
//! the INFO line `Unsuccessful command ended with FailureDetail: ...` (:1160-1163), no
//! `BuildCompleteEvent` (:1172) and the `BuildToolLogs` event with what the collection holds
//! (:1190). Then the crash reaches the dispatcher (exit code 37).
//!
//! The checked exception of a project file's bad flag is the other case: the `checkState` of
//! `BuildResult.setUnhandledThrowable` (BuildResult.java:125-128) throws at the start of
//! `stopRequest`, so none of it runs.
//!
//! Not Java tests (Java has no test of these paths). The crash is injected where Java has the
//! same seam: a module's `registerSpawnStrategies`, which the `ExecutionTool` constructor calls
//! inside `buildTargets` (ExecutionTool.java:151). The server-log records go to the process's one
//! sink; the tests take turns and each reads only the records of its own command.

use std::sync::{Arc, Mutex};

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_protos::build_event_stream::{BuildEvent, build_event::Payload};
use blaze_util::server_logger::{self, Level};
use prost::Message;

const BUILD_TOOL: &str = "com.google.devtools.build.lib.buildtool.BuildTool";

type Record = (Level, String, String, String);

static RECORDS: Mutex<Vec<Record>> = Mutex::new(Vec::new());
static SERIAL: Mutex<()> = Mutex::new(());

fn capture(level: Level, class: &str, method: &str, message: &str, _cause: Option<&str>) {
    RECORDS.lock().unwrap().push((
        level,
        class.to_owned(),
        method.to_owned(),
        message.to_owned(),
    ));
}

/// The INFO records of `BuildTool.stopRequest` since the last call.
fn take_stop_request_records() -> Vec<String> {
    std::mem::take(&mut *RECORDS.lock().unwrap())
        .into_iter()
        .filter(|(level, class, method, _)| {
            *level == Level::Info && class == BUILD_TOOL && method == "stopRequest"
        })
        .map(|(_, _, _, message)| message)
        .collect()
}

/// The payloads of the build event protocol's binary file.
fn read_payloads(path: &std::path::Path) -> Vec<Payload> {
    let bytes = std::fs::read(path).unwrap();
    let mut buf: &[u8] = &bytes;
    let mut payloads = Vec::new();
    while !buf.is_empty() {
        let event = BuildEvent::decode_length_delimited(&mut buf).unwrap();
        payloads.extend(event.payload);
    }
    payloads
}

/// A module whose `registerSpawnStrategies` throws a `RuntimeException`.
struct CrashingSpawnStrategiesModule;

impl blaze_runtime::module::OptionsSupplier for CrashingSpawnStrategiesModule {}

impl blaze_runtime::module::BlazeModule for CrashingSpawnStrategiesModule {
    fn name(&self) -> &'static str {
        "BuildCrashStopRequestTest.CrashingSpawnStrategiesModule"
    }

    fn register_spawn_strategies(
        &self,
        _registry_builder: &mut blaze_exec::exec::spawn_strategy_registry::SpawnStrategyRegistryBuilder,
        _env: &blaze_exec::exec::exec_command_environment::ExecCommandEnvironment,
    ) -> Result<(), blaze_exec::exec::spawn_strategy_registry::AbruptExitException> {
        panic!("RuntimeException: injected crash in registerSpawnStrategies")
    }
}

#[test]
fn blaze_only_a_crash_in_process_request_still_runs_stop_request() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    server_logger::set_sink(capture);
    let mut t =
        BuildIntegrationTestCase::new_with_modules(vec![Arc::new(CrashingSpawnStrategiesModule)]);
    t.write(
        "hello/BUILD",
        &["genrule(name = \"hello\", outs = [\"hello.out\"], cmd = \"touch $@\")"],
    );
    let bep = tempfile::tempdir().unwrap();
    let bep_file = bep.path().join("bep.bin");
    t.add_options(&[&format!("--build_event_binary_file={}", bep_file.display())]);
    take_stop_request_records();
    let exit_code = t
        .build_target(&["//hello:hello"])
        .get_exit_code()
        .get_numeric_exit_code();
    assert_eq!(exit_code, 37);

    let records = take_stop_request_records();
    assert_eq!(records.len(), 1, "{records:?}");
    assert!(
        records[0].starts_with("Unsuccessful command ended with FailureDetail: "),
        "{records:?}"
    );
    assert!(
        records[0].contains("injected crash in registerSpawnStrategies"),
        "{records:?}"
    );

    let payloads = read_payloads(&bep_file);
    assert!(
        !payloads.iter().any(|p| matches!(p, Payload::Finished(_))),
        "a BuildCompleteEvent was posted: {payloads:?}"
    );
    let tool_logs: Vec<_> = payloads
        .iter()
        .filter_map(|p| match p {
            Payload::BuildToolLogs(logs) => Some(logs),
            _ => None,
        })
        .collect();
    assert_eq!(tool_logs.len(), 1, "{payloads:?}");
    let names: Vec<&str> = tool_logs[0].log.iter().map(|f| f.name.as_str()).collect();
    assert!(!names.contains(&"elapsed time"), "{names:?}");
    assert!(!names.contains(&"process stats"), "{names:?}");
}

#[test]
fn blaze_only_the_check_state_crash_of_stop_request_runs_none_of_it() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    server_logger::set_sink(capture);
    let mut t = BuildIntegrationTestCase::new();
    t.write(
        "hello/BUILD",
        &["genrule(name = \"hello\", outs = [\"hello.out\"], cmd = \"touch $@\")"],
    );
    t.write_project_scl_definition(
        "test/project_proto.scl",
        /* also_write_build_file= */ true,
    );
    t.write(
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
            "          flags = [\"--compilation_mode=bogus\"],",
            "          is_default = True,",
            "      )",
            "  ],",
            ")",
        ],
    );
    let bep = tempfile::tempdir().unwrap();
    let bep_file = bep.path().join("bep.bin");
    t.add_options(&[
        "--enforce_project_configs",
        &format!("--build_event_binary_file={}", bep_file.display()),
    ]);
    take_stop_request_records();
    let exit_code = t
        .build_target(&["//hello:hello"])
        .get_exit_code()
        .get_numeric_exit_code();
    assert_eq!(exit_code, 37);

    let records = take_stop_request_records();
    assert_eq!(records, Vec::<String>::new());

    let payloads = read_payloads(&bep_file);
    assert!(
        !payloads.iter().any(|p| matches!(p, Payload::Finished(_))),
        "a BuildCompleteEvent was posted: {payloads:?}"
    );
    assert!(
        !payloads
            .iter()
            .any(|p| matches!(p, Payload::BuildToolLogs(_))),
        "a BuildToolLogs event was posted: {payloads:?}"
    );
}
