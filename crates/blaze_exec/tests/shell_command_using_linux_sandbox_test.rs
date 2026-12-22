//! The `linux-sandbox` part of `src/test/java/com/google/devtools/build/lib/shell/CommandUsingLinuxSandboxTest.java`.
//!
//! The tests need `LinuxSandboxCommandLineBuilder` (lib/sandbox), which is in this crate; the
//! rest of the Java class (`testCommand_echo`) stays in
//! `blaze_shell/tests/command_using_linux_sandbox_test.rs`, which is below this crate.

mod cpu_time_spender;

use blaze_exec::sandbox::LinuxSandboxCommandLineBuilder;
use blaze_shell::Command;
use blaze_util::java_duration::JavaDuration;
use blaze_vfs::{DigestHashFunction, Path, PathFragment, UnixFileSystem};
use indexmap::IndexMap;

/// The oracle's install base, which holds the `linux-sandbox` binary of Bazel 9.3.2 (the Java
/// test takes it from its runfiles, `TestConstants.LINUX_SANDBOX_PATH`).
const ORACLE_INSTALL_BASE: &str =
    ".cache/blaze/oracle-out/ur/install/58cf1ecbff441bac762b0050d6da21e9";

/// `getLinuxSandboxPath()`.
// Java: com/google/devtools/build/lib/shell/CommandUsingLinuxSandboxTest.java:50 CommandUsingLinuxSandboxTest.getLinuxSandboxPath
fn get_linux_sandbox_path() -> Path {
    let home = std::env::var("HOME").expect("HOME is set");
    let install_base = std::path::Path::new(&home).join(ORACLE_INSTALL_BASE);
    let linux_sandbox = install_base.join("linux-sandbox");
    // Java runs the tool from the runfiles, where the test's data dependency puts it; a
    // missing one fails the test.
    assert!(
        linux_sandbox.exists(),
        "the oracle's linux-sandbox is missing: {}",
        linux_sandbox.display()
    );
    // createFileSystem(): new UnixFileSystem(DigestHashFunction.SHA256, "").
    let test_fs = UnixFileSystem::create(DigestHashFunction::Sha256);
    Path::create(
        PathFragment::create(linux_sandbox.to_str().unwrap()),
        &test_fs,
    )
}

/// `System.getenv()`.
fn getenv() -> IndexMap<String, String> {
    std::env::vars().collect()
}

// Java: com/google/devtools/build/lib/shell/CommandUsingLinuxSandboxTest.java:70 CommandUsingLinuxSandboxTest.testLinuxSandboxedCommand_echo
#[test]
fn test_linux_sandboxed_command_echo() {
    // assumeTrue(OS.getCurrent() != OS.WINDOWS) and != OS.DARWIN: Blaze runs on Linux only.
    let linux_sandbox_path = get_linux_sandbox_path();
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

/// `getCpuTimeSpenderPath()`: the `spend_cpu_time` binary of this crate.
// Java: com/google/devtools/build/lib/shell/CommandUsingLinuxSandboxTest.java:54 CommandUsingLinuxSandboxTest.getCpuTimeSpenderPath
fn get_cpu_time_spender_path() -> Path {
    let test_fs = UnixFileSystem::create(DigestHashFunction::Sha256);
    Path::create(
        PathFragment::create(cpu_time_spender::cpu_time_spender_file().to_str().unwrap()),
        &test_fs,
    )
}

// Java: com/google/devtools/build/lib/shell/CommandUsingLinuxSandboxTest.java:89 CommandUsingLinuxSandboxTest.checkLinuxSandboxStatistics
fn check_linux_sandbox_statistics(
    user_time_to_spend: JavaDuration,
    system_time_to_spend: JavaDuration,
) {
    let command_arguments = [
        get_cpu_time_spender_path().get_path_string().to_string(),
        user_time_to_spend.to_seconds().to_string(),
        system_time_to_spend.to_seconds().to_string(),
    ];

    // TestUtils.createUniqueTmpDir(testFS)
    let output_dir = tempfile::tempdir().unwrap();
    let test_fs = UnixFileSystem::create(DigestHashFunction::Sha256);
    let statistics_file_path = Path::create(
        PathFragment::create(output_dir.path().join("stats.out").to_str().unwrap()),
        &test_fs,
    );

    let mut builder =
        LinuxSandboxCommandLineBuilder::command_line_builder(get_linux_sandbox_path());
    builder.set_statistics_path(statistics_file_path.clone());
    let full_command_line = builder.build_for_command(&command_arguments);

    cpu_time_spender::execute_command_and_check_statistics_about_cpu_time_spent(
        user_time_to_spend,
        system_time_to_spend,
        full_command_line,
        &statistics_file_path,
    );
}

// Java: com/google/devtools/build/lib/shell/CommandUsingLinuxSandboxTest.java:110 CommandUsingLinuxSandboxTest.testLinuxSandboxedCommand_withStatistics_spendUserTime
#[test]
fn test_linux_sandboxed_command_with_statistics_spend_user_time() {
    // assumeTrue(OS.getCurrent() != OS.WINDOWS) and != OS.DARWIN: Blaze runs on Linux only.
    let user_time_to_spend = JavaDuration::of_seconds(10);
    let system_time_to_spend = JavaDuration::ZERO;

    check_linux_sandbox_statistics(user_time_to_spend, system_time_to_spend);
}

// Java: com/google/devtools/build/lib/shell/CommandUsingLinuxSandboxTest.java:124 CommandUsingLinuxSandboxTest.testLinuxSandboxedCommand_withStatistics_spendSystemTime
#[test]
fn test_linux_sandboxed_command_with_statistics_spend_system_time() {
    // assumeTrue(OS.getCurrent() != OS.WINDOWS) and != OS.DARWIN: Blaze runs on Linux only.
    let user_time_to_spend = JavaDuration::ZERO;
    let system_time_to_spend = JavaDuration::of_seconds(10);

    check_linux_sandbox_statistics(user_time_to_spend, system_time_to_spend);
}

// Java: com/google/devtools/build/lib/shell/CommandUsingLinuxSandboxTest.java:138 CommandUsingLinuxSandboxTest.testLinuxSandboxedCommand_withStatistics_spendUserAndSystemTime
#[test]
fn test_linux_sandboxed_command_with_statistics_spend_user_and_system_time() {
    // assumeTrue(OS.getCurrent() != OS.WINDOWS) and != OS.DARWIN: Blaze runs on Linux only.
    let user_time_to_spend = JavaDuration::of_seconds(10);
    let system_time_to_spend = JavaDuration::of_seconds(10);

    check_linux_sandbox_statistics(user_time_to_spend, system_time_to_spend);
}
