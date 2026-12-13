//! The `linux-sandbox` part of `src/test/java/com/google/devtools/build/lib/shell/CommandUsingLinuxSandboxTest.java`.
//!
//! The test needs `LinuxSandboxCommandLineBuilder` (lib/sandbox), which is in this crate; the
//! rest of the Java class (`testCommand_echo` and the statistics variants) stays in
//! `blaze_shell/tests/command_using_linux_sandbox_test.rs`, which is below this crate.

use blaze_exec::sandbox::LinuxSandboxCommandLineBuilder;
use blaze_shell::Command;
use blaze_vfs::{DigestHashFunction, Path, PathFragment, UnixFileSystem};
use indexmap::IndexMap;

/// The oracle's install base, which holds the `linux-sandbox` binary of Bazel 9.3.2 (the Java
/// test takes it from its runfiles, `TestConstants.LINUX_SANDBOX_PATH`).
const ORACLE_INSTALL_BASE: &str =
    ".cache/blaze/oracle-out/ur/install/58cf1ecbff441bac762b0050d6da21e9";

/// `getLinuxSandboxPath()`; `None` when the oracle's linux-sandbox is not available (as the
/// sandboxed spawn runner tests of this crate do).
// Java: com/google/devtools/build/lib/shell/CommandUsingLinuxSandboxTest.java:50 CommandUsingLinuxSandboxTest.getLinuxSandboxPath
fn get_linux_sandbox_path() -> Option<Path> {
    let home = std::env::var("HOME").ok()?;
    let install_base = std::path::Path::new(&home).join(ORACLE_INSTALL_BASE);
    let linux_sandbox = install_base.join("linux-sandbox");
    if !linux_sandbox.exists() {
        eprintln!("skipped: {} has no linux-sandbox", install_base.display());
        return None;
    }
    // createFileSystem(): new UnixFileSystem(DigestHashFunction.SHA256, "").
    let test_fs = UnixFileSystem::create(DigestHashFunction::Sha256);
    Some(Path::create(
        PathFragment::create(linux_sandbox.to_str().unwrap()),
        &test_fs,
    ))
}

/// `System.getenv()`.
fn getenv() -> IndexMap<String, String> {
    std::env::vars().collect()
}

// Java: com/google/devtools/build/lib/shell/CommandUsingLinuxSandboxTest.java:70 CommandUsingLinuxSandboxTest.testLinuxSandboxedCommand_echo
#[test]
fn test_linux_sandboxed_command_echo() {
    // assumeTrue(OS.getCurrent() != OS.WINDOWS) and != OS.DARWIN: Blaze runs on Linux only.
    let Some(linux_sandbox_path) = get_linux_sandbox_path() else {
        return;
    };
    let command_arguments = ["echo", "sleep furiously"];

    let full_command_line =
        LinuxSandboxCommandLineBuilder::command_line_builder(linux_sandbox_path)
            .build_for_command(&command_arguments);

    let command = Command::new(full_command_line, &getenv());
    let command_result = command.execute().unwrap();

    assert!(command_result.termination_status().success());
    assert!(
        command_result
            .stdout_stream()
            .to_string()
            .contains("sleep furiously")
    );
}
