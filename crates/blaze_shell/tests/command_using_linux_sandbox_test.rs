//! Port of `src/test/java/com/google/devtools/build/lib/shell/CommandUsingLinuxSandboxTest.java`.

mod common;

use blaze_shell::Command;

#[test]
fn test_command_echo() {
    let command = Command::new(
        common::strings(&["echo", "colorless green ideas"]),
        &common::getenv(),
    );
    let command_result = command.execute().unwrap();
    assert!(command_result.termination_status().success());
    assert!(
        command_result
            .stdout_stream()
            .to_string()
            .contains("colorless green ideas")
    );
}

#[test]
#[ignore = "moved: runs as blaze_exec/tests/shell_command_using_linux_sandbox_test.rs test_linux_sandboxed_command_echo (LinuxSandboxCommandLineBuilder lives in blaze_exec, above this crate)"]
fn test_linux_sandboxed_command_echo() {}

#[test]
#[ignore = "waits on Execution 3 (exec-6): the cpu_time_spender test binary is not ported; LinuxSandboxCommandLineBuilder is in blaze_exec now, and the test moves beside blaze_exec/tests/shell_command_using_linux_sandbox_test.rs when the binary is"]
fn test_linux_sandboxed_command_with_statistics_spend_user_time() {}

#[test]
#[ignore = "waits on Execution 3 (exec-6): the cpu_time_spender test binary is not ported; LinuxSandboxCommandLineBuilder is in blaze_exec now, and the test moves beside blaze_exec/tests/shell_command_using_linux_sandbox_test.rs when the binary is"]
fn test_linux_sandboxed_command_with_statistics_spend_system_time() {}

#[test]
#[ignore = "waits on Execution 3 (exec-6): the cpu_time_spender test binary is not ported; LinuxSandboxCommandLineBuilder is in blaze_exec now, and the test moves beside blaze_exec/tests/shell_command_using_linux_sandbox_test.rs when the binary is"]
fn test_linux_sandboxed_command_with_statistics_spend_user_and_system_time() {}
