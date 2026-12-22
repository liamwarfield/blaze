//! The `spend_cpu_time` test tool for the tests that check execution statistics: the parts of
//! `SpawnRunnerTestUtil` that copy it.

use blaze_util::java_duration::JavaDuration;
use blaze_vfs::Path;

/// `TestConstants.CPU_TIME_SPENDER_PATH` in the runfiles: here the `spend_cpu_time` binary of
/// this crate (`src/bin/spend_cpu_time.rs`), which Cargo builds for the integration tests.
pub fn cpu_time_spender_file() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_BIN_EXE_spend_cpu_time"))
}

/// Copies the `spend_cpu_time` tool into `destination_directory_path` and makes it executable.
// Java: src/test/java/com/google/devtools/build/lib/sandbox/SpawnRunnerTestUtil.java:219 SpawnRunnerTestUtil.copyCpuTimeSpenderIntoPath
#[allow(dead_code)]
pub fn copy_cpu_time_spender_into_path(destination_directory_path: &Path) -> Path {
    let real_cpu_time_spender_file = cpu_time_spender_file();
    assert!(
        real_cpu_time_spender_file.exists(),
        "IllegalStateException: spend_cpu_time not found"
    );
    let destination_cpu_time_spender_path =
        copy_file_to_path(&real_cpu_time_spender_file, destination_directory_path);
    destination_cpu_time_spender_path
        .set_executable(true)
        .unwrap();
    destination_cpu_time_spender_path
}

/// Copies `source_file` into `destination_directory_path` under its own name.
// Java: src/test/java/com/google/devtools/build/lib/sandbox/SpawnRunnerTestUtil.java:174 SpawnRunnerTestUtil.copyFileToPath
#[allow(dead_code)]
pub fn copy_file_to_path(source_file: &std::path::Path, destination_directory_path: &Path) -> Path {
    assert!(
        source_file.exists(),
        "IllegalArgumentException: source file to copy does not exist"
    );
    assert!(
        destination_directory_path.exists(),
        "IllegalArgumentException: destination directory to copy to does not exist"
    );
    let destination_file_path = destination_directory_path.get_relative_str(
        source_file
            .file_name()
            .and_then(|n| n.to_str())
            .expect("a file name"),
    );
    assert!(
        !destination_file_path.exists(),
        "IllegalStateException: destination file already exists"
    );
    std::fs::copy(source_file, destination_file_path.get_path_string()).unwrap();
    destination_file_path
}

/// Runs `full_command_line` and checks the CPU times its statistics file reports: user time at
/// least `user_time_to_spend` and at most 9 s more; system time at least `system_time_to_spend`
/// (Java leaves the upper bound of the system time out, as it fails under heavy load).
// Java: src/test/java/com/google/devtools/build/lib/shell/ExecutionStatisticsTestUtil.java:39 ExecutionStatisticsTestUtil.executeCommandAndCheckStatisticsAboutCpuTimeSpent
#[allow(dead_code)]
pub fn execute_command_and_check_statistics_about_cpu_time_spent(
    user_time_to_spend: JavaDuration,
    system_time_to_spend: JavaDuration,
    full_command_line: Vec<String>,
    statistics_file_path: &Path,
) {
    let user_time_lower_bound = user_time_to_spend;
    // userTimeToSpend.plusSeconds(9)
    let user_time_upper_bound = JavaDuration::of_seconds_adjusted(
        user_time_to_spend.to_seconds() + 9,
        i64::from(user_time_to_spend.get_nano()),
    );
    let system_time_lower_bound = system_time_to_spend;

    let env: indexmap::IndexMap<String, String> = std::env::vars().collect();
    let command = blaze_shell::Command::new(full_command_line, &env);
    let command_result = command.execute().unwrap();
    assert!(command_result.termination_status().success());

    let resource_usage =
        blaze_shell::execution_statistics::ExecutionStatistics::get_resource_usage(
            statistics_file_path,
        )
        .unwrap();
    let resource_usage = resource_usage.expect("the statistics file has a resource usage");

    let user_time = resource_usage.get_user_execution_time();
    assert!(user_time >= user_time_lower_bound, "{user_time:?}");
    assert!(user_time <= user_time_upper_bound, "{user_time:?}");

    let system_time = resource_usage.get_system_execution_time();
    assert!(system_time >= system_time_lower_bound, "{system_time:?}");
}
