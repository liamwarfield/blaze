//! Port of `src/test/java/com/google/devtools/build/lib/shell/CommandUsingProcessWrapperTest.java`.

mod common;

use blaze_shell::Command;

#[test]
fn test_command_echo() {
    let command = Command::new(
        common::strings(&["echo", "worker bees can leave"]),
        &common::getenv(),
    );
    let command_result = command.execute().unwrap();
    assert!(command_result.termination_status().success());
    assert!(
        command_result
            .stdout_stream()
            .to_string()
            .contains("worker bees can leave")
    );
}

#[test]
#[ignore = "moved: runs as blaze_exec/tests/shell_command_using_process_wrapper_test.rs test_process_wrapped_command_echo (ProcessWrapper lives in blaze_exec, above this crate)"]
fn test_process_wrapped_command_echo() {}

#[test]
#[ignore = "waits on Execution 3 (exec-6): the cpu_time_spender test binary is not ported; ProcessWrapper is in blaze_exec now, and the test moves beside blaze_exec/tests/shell_command_using_process_wrapper_test.rs when the binary is"]
fn test_process_wrapped_command_with_statistics_spend_user_time() {}

#[test]
#[ignore = "waits on Execution 3 (exec-6): the cpu_time_spender test binary is not ported; ProcessWrapper is in blaze_exec now, and the test moves beside blaze_exec/tests/shell_command_using_process_wrapper_test.rs when the binary is"]
fn test_process_wrapped_command_with_statistics_spend_system_time() {}

#[test]
#[ignore = "waits on Execution 3 (exec-6): the cpu_time_spender test binary is not ported; ProcessWrapper is in blaze_exec now, and the test moves beside blaze_exec/tests/shell_command_using_process_wrapper_test.rs when the binary is"]
fn test_process_wrapped_command_with_statistics_spend_user_and_system_time() {}
