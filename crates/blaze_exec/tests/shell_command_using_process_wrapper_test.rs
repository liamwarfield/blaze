//! The `process-wrapper` part of `src/test/java/com/google/devtools/build/lib/shell/CommandUsingProcessWrapperTest.java`.
//!
//! The tests need `ProcessWrapper` (lib/runtime), which is in this crate; the rest of the Java
//! class (`testCommand_echo`) stays in `blaze_shell/tests/command_using_process_wrapper_test.rs`,
//! which is below this crate.

mod cpu_time_spender;

use blaze_exec::actions::{ActionInputRef, BasicActionInput};
use blaze_exec::runtime::ProcessWrapper;
use blaze_shell::Command;
use blaze_util::java_duration::JavaDuration;
use blaze_vfs::PathFragment;
use indexmap::IndexMap;

/// The oracle's install base, which holds the `process-wrapper` binary of Bazel 9.3.2 (the Java
/// test takes it from its runfiles, `TestConstants.PROCESS_WRAPPER_PATH`).
const ORACLE_INSTALL_BASE: &str =
    ".cache/blaze/oracle-out/ur/install/58cf1ecbff441bac762b0050d6da21e9";

/// `getProcessWrapper()`.
// Java: com/google/devtools/build/lib/shell/CommandUsingProcessWrapperTest.java:44 CommandUsingProcessWrapperTest.getProcessWrapper
fn get_process_wrapper() -> ProcessWrapper {
    let home = std::env::var("HOME").expect("HOME is set");
    let install_base = std::path::Path::new(&home).join(ORACLE_INSTALL_BASE);
    let process_wrapper = install_base.join("process-wrapper");
    // Java runs the tool from the runfiles, where the test's data dependency puts it; a
    // missing one fails the test.
    assert!(
        process_wrapper.exists(),
        "the oracle's process-wrapper is missing: {}",
        process_wrapper.display()
    );
    let path = PathFragment::create(process_wrapper.to_str().unwrap());
    ProcessWrapper::new(
        path.clone(),
        // ActionInputHelper.fromPath(path)
        ActionInputRef::new(BasicActionInput::from_path_fragment(path.clone())),
        /* kill_delay= */ None,
        /* graceful_sigterm= */ false,
    )
}

/// `System.getenv()`.
fn getenv() -> IndexMap<String, String> {
    std::env::vars().collect()
}

// Java: com/google/devtools/build/lib/shell/CommandUsingProcessWrapperTest.java:71 CommandUsingProcessWrapperTest.testProcessWrappedCommand_echo
#[test]
fn test_process_wrapped_command_echo() {
    let process_wrapper = get_process_wrapper();
    let command_arguments = vec!["echo".to_string(), "even drones can fly away".to_string()];

    let full_command_line = process_wrapper
        .command_line_builder(command_arguments)
        .build();

    let command = Command::new(full_command_line, &getenv());
    let command_result = command.execute().unwrap();

    assert!(command_result.termination_status().success());
    assert!(
        command_result
            .stdout_stream()
            .to_string()
            .contains("even drones can fly away")
    );
}

/// `getCpuTimeSpenderPath()`: the `spend_cpu_time` binary of this crate.
// Java: com/google/devtools/build/lib/shell/CommandUsingProcessWrapperTest.java:55 CommandUsingProcessWrapperTest.getCpuTimeSpenderPath
fn get_cpu_time_spender_path() -> String {
    cpu_time_spender::cpu_time_spender_file()
        .to_str()
        .unwrap()
        .to_string()
}

// Java: com/google/devtools/build/lib/shell/CommandUsingProcessWrapperTest.java:83 CommandUsingProcessWrapperTest.checkProcessWrapperStatistics
fn check_process_wrapper_statistics(
    user_time_to_spend: JavaDuration,
    system_time_to_spend: JavaDuration,
) {
    let command_arguments = vec![
        get_cpu_time_spender_path(),
        user_time_to_spend.to_seconds().to_string(),
        system_time_to_spend.to_seconds().to_string(),
    ];

    // TestUtils.createUniqueTmpDir(fs)
    let output_dir = tempfile::tempdir().unwrap();
    let test_fs = blaze_vfs::UnixFileSystem::create(blaze_vfs::DigestHashFunction::Sha256);
    let statistics_file_path = blaze_vfs::Path::create(
        PathFragment::create(output_dir.path().join("stats.out").to_str().unwrap()),
        &test_fs,
    );

    let mut builder = get_process_wrapper().command_line_builder(command_arguments);
    builder.set_statistics_path(statistics_file_path.as_fragment().clone());
    let full_command_line = builder.build();

    cpu_time_spender::execute_command_and_check_statistics_about_cpu_time_spent(
        user_time_to_spend,
        system_time_to_spend,
        full_command_line,
        &statistics_file_path,
    );
}

// Java: com/google/devtools/build/lib/shell/CommandUsingProcessWrapperTest.java:105 CommandUsingProcessWrapperTest.testProcessWrappedCommand_withStatistics_spendUserTime
#[test]
fn test_process_wrapped_command_with_statistics_spend_user_time() {
    let user_time_to_spend = JavaDuration::of_seconds(10);
    let system_time_to_spend = JavaDuration::ZERO;

    check_process_wrapper_statistics(user_time_to_spend, system_time_to_spend);
}

// Java: com/google/devtools/build/lib/shell/CommandUsingProcessWrapperTest.java:113 CommandUsingProcessWrapperTest.testProcessWrappedCommand_withStatistics_spendSystemTime
#[test]
fn test_process_wrapped_command_with_statistics_spend_system_time() {
    let user_time_to_spend = JavaDuration::ZERO;
    let system_time_to_spend = JavaDuration::of_seconds(10);

    check_process_wrapper_statistics(user_time_to_spend, system_time_to_spend);
}

// Java: com/google/devtools/build/lib/shell/CommandUsingProcessWrapperTest.java:121 CommandUsingProcessWrapperTest.testProcessWrappedCommand_withStatistics_spendUserAndSystemTime
#[test]
fn test_process_wrapped_command_with_statistics_spend_user_and_system_time() {
    let user_time_to_spend = JavaDuration::of_seconds(10);
    let system_time_to_spend = JavaDuration::of_seconds(10);

    check_process_wrapper_statistics(user_time_to_spend, system_time_to_spend);
}
