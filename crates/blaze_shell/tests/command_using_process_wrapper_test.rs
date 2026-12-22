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

// Moved: `test_process_wrapped_command_echo` runs in blaze_exec (the sandbox and process-wrapper launchers are there, above this crate):
// crates/blaze_exec/tests/shell_command_using_process_wrapper_test.rs `test_process_wrapped_command_echo`.

// Moved: `test_process_wrapped_command_with_statistics_spend_user_time` runs in blaze_exec (the sandbox and process-wrapper launchers are there, above this crate):
// crates/blaze_exec/tests/shell_command_using_process_wrapper_test.rs `test_process_wrapped_command_with_statistics_spend_user_time`.

// Moved: `test_process_wrapped_command_with_statistics_spend_system_time` runs in blaze_exec (the sandbox and process-wrapper launchers are there, above this crate):
// crates/blaze_exec/tests/shell_command_using_process_wrapper_test.rs `test_process_wrapped_command_with_statistics_spend_system_time`.

// Moved: `test_process_wrapped_command_with_statistics_spend_user_and_system_time` runs in blaze_exec (the sandbox and process-wrapper launchers are there, above this crate):
// crates/blaze_exec/tests/shell_command_using_process_wrapper_test.rs `test_process_wrapped_command_with_statistics_spend_user_and_system_time`.
