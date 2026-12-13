//! The `process-wrapper` part of `src/test/java/com/google/devtools/build/lib/shell/CommandUsingProcessWrapperTest.java`.
//!
//! The test needs `ProcessWrapper` (lib/runtime), which is in this crate; the rest of the Java
//! class (`testCommand_echo` and the statistics variants) stays in
//! `blaze_shell/tests/command_using_process_wrapper_test.rs`, which is below this crate.

use blaze_exec::actions::{ActionInputRef, BasicActionInput};
use blaze_exec::runtime::ProcessWrapper;
use blaze_shell::Command;
use blaze_vfs::PathFragment;
use indexmap::IndexMap;

/// The oracle's install base, which holds the `process-wrapper` binary of Bazel 9.3.2 (the Java
/// test takes it from its runfiles, `TestConstants.PROCESS_WRAPPER_PATH`).
const ORACLE_INSTALL_BASE: &str =
    ".cache/blaze/oracle-out/ur/install/58cf1ecbff441bac762b0050d6da21e9";

/// `getProcessWrapper()`; `None` when the oracle's process-wrapper is not available (as the
/// sandboxed spawn runner tests of this crate do).
// Java: com/google/devtools/build/lib/shell/CommandUsingProcessWrapperTest.java:44 CommandUsingProcessWrapperTest.getProcessWrapper
fn get_process_wrapper() -> Option<ProcessWrapper> {
    let home = std::env::var("HOME").ok()?;
    let install_base = std::path::Path::new(&home).join(ORACLE_INSTALL_BASE);
    let process_wrapper = install_base.join("process-wrapper");
    if !process_wrapper.exists() {
        eprintln!("skipped: {} has no process-wrapper", install_base.display());
        return None;
    }
    let path = PathFragment::create(process_wrapper.to_str().unwrap());
    Some(ProcessWrapper::new(
        path.clone(),
        // ActionInputHelper.fromPath(path)
        ActionInputRef::new(BasicActionInput::from_path_fragment(path.clone())),
        /* kill_delay= */ None,
        /* graceful_sigterm= */ false,
    ))
}

/// `System.getenv()`.
fn getenv() -> IndexMap<String, String> {
    std::env::vars().collect()
}

// Java: com/google/devtools/build/lib/shell/CommandUsingProcessWrapperTest.java:71 CommandUsingProcessWrapperTest.testProcessWrappedCommand_echo
#[test]
fn test_process_wrapped_command_echo() {
    let Some(process_wrapper) = get_process_wrapper() else {
        return;
    };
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
