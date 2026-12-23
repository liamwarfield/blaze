//! Port of `src/test/java/com/google/devtools/build/lib/actions/ActionResultTest.java`.

use blaze_exec::actions::{ActionResult, SpawnResult, SpawnResultBuilder, Status};

/// `new SpawnResult.Builder()` with the test's values, `.setStatus(SUCCESS)
/// .setRunnerName("test").build()`.
fn spawn_result(set: impl FnOnce(&mut SpawnResultBuilder)) -> SpawnResult {
    let mut builder = SpawnResultBuilder::new();
    set(&mut builder);
    builder
        .set_status(Status::Success)
        .set_runner_name("test")
        .build()
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ActionResultTest.java:29 ActionResultTest.testCumulativeCommandExecutionTime_noSpawnResults
#[test]
fn test_cumulative_command_execution_time_no_spawn_results() {
    let action_result = ActionResult::create(Vec::new());
    assert_eq!(
        action_result.cumulative_command_execution_wall_time_in_ms(),
        0
    );
    assert_eq!(
        action_result.cumulative_command_execution_cpu_time_in_ms(),
        0
    );
    assert_eq!(
        action_result.cumulative_command_execution_user_time_in_ms(),
        0
    );
    assert_eq!(
        action_result.cumulative_command_execution_system_time_in_ms(),
        0
    );
    assert_eq!(
        action_result.cumulative_command_execution_block_output_operations(),
        None
    );
    assert_eq!(
        action_result.cumulative_command_execution_block_input_operations(),
        None
    );
    assert_eq!(
        action_result.cumulative_command_execution_involuntary_context_switches(),
        None
    );
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ActionResultTest.java:42 ActionResultTest.testCumulativeCommandExecutionTime_oneSpawnResult
#[test]
fn test_cumulative_command_execution_time_one_spawn_result() {
    let spawn_result = spawn_result(|b| {
        b.set_wall_time_in_ms(1984)
            .set_user_time_in_ms(225)
            .set_system_time_in_ms(42)
            .set_num_block_output_operations(10)
            .set_num_block_input_operations(20)
            .set_num_involuntary_context_switches(30);
    });
    let action_result = ActionResult::create(vec![spawn_result]);

    assert_eq!(
        action_result.cumulative_command_execution_wall_time_in_ms(),
        1984
    );
    assert_eq!(
        action_result.cumulative_command_execution_cpu_time_in_ms(),
        267
    );
    assert_eq!(
        action_result.cumulative_command_execution_user_time_in_ms(),
        225
    );

    assert_eq!(
        action_result.cumulative_command_execution_system_time_in_ms(),
        42
    );
    assert_eq!(
        action_result.cumulative_command_execution_block_output_operations(),
        Some(10)
    );
    assert_eq!(
        action_result.cumulative_command_execution_block_input_operations(),
        Some(20)
    );
    assert_eq!(
        action_result.cumulative_command_execution_involuntary_context_switches(),
        Some(30)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ActionResultTest.java:68 ActionResultTest.testCumulativeCommandExecutionTime_manySpawnResults
#[test]
fn test_cumulative_command_execution_time_many_spawn_results() {
    let spawn_result1 = spawn_result(|b| {
        b.set_wall_time_in_ms(1979)
            .set_user_time_in_ms(1)
            .set_system_time_in_ms(33)
            .set_num_block_output_operations(10)
            .set_num_block_input_operations(20)
            .set_num_involuntary_context_switches(30);
    });
    let spawn_result2 = spawn_result(|b| {
        b.set_wall_time_in_ms(4)
            .set_user_time_in_ms(1)
            .set_system_time_in_ms(7)
            .set_num_block_output_operations(100)
            .set_num_block_input_operations(200)
            .set_num_involuntary_context_switches(300);
    });
    let spawn_result3 = spawn_result(|b| {
        b.set_wall_time_in_ms(1)
            .set_user_time_in_ms(2)
            .set_system_time_in_ms(2)
            .set_num_block_output_operations(1000)
            .set_num_block_input_operations(2000)
            .set_num_involuntary_context_switches(3000);
    });
    let action_result = ActionResult::create(vec![spawn_result1, spawn_result2, spawn_result3]);

    assert_eq!(
        action_result.cumulative_command_execution_wall_time_in_ms(),
        1984
    );
    assert_eq!(
        action_result.cumulative_command_execution_cpu_time_in_ms(),
        46
    );
    assert_eq!(
        action_result.cumulative_command_execution_user_time_in_ms(),
        4
    );

    assert_eq!(
        action_result.cumulative_command_execution_system_time_in_ms(),
        42
    );
    assert_eq!(
        action_result.cumulative_command_execution_block_output_operations(),
        Some(1110)
    );
    assert_eq!(
        action_result.cumulative_command_execution_block_input_operations(),
        Some(2220)
    );

    assert_eq!(
        action_result.cumulative_command_execution_involuntary_context_switches(),
        Some(3330)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ActionResultTest.java:118 ActionResultTest.testCumulativeCommandExecutionTime_manyEmptySpawnResults
#[test]
fn test_cumulative_command_execution_time_many_empty_spawn_results() {
    let action_result = ActionResult::create(vec![
        spawn_result(|_| {}),
        spawn_result(|_| {}),
        spawn_result(|_| {}),
    ]);
    assert_eq!(
        action_result.cumulative_command_execution_wall_time_in_ms(),
        0
    );
    assert_eq!(
        action_result.cumulative_command_execution_cpu_time_in_ms(),
        0
    );
    assert_eq!(
        action_result.cumulative_command_execution_user_time_in_ms(),
        0
    );
    assert_eq!(
        action_result.cumulative_command_execution_system_time_in_ms(),
        0
    );
    assert_eq!(
        action_result.cumulative_command_execution_block_output_operations(),
        None
    );
    assert_eq!(
        action_result.cumulative_command_execution_block_input_operations(),
        None
    );
    assert_eq!(
        action_result.cumulative_command_execution_involuntary_context_switches(),
        None
    );
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ActionResultTest.java:146 ActionResultTest.testCumulativeCommandExecutionTime_manySpawnResults_butOnlyUserTime
#[test]
fn test_cumulative_command_execution_time_many_spawn_results_but_only_user_time() {
    let action_result = ActionResult::create(vec![
        spawn_result(|b| {
            b.set_user_time_in_ms(2);
        }),
        spawn_result(|b| {
            b.set_user_time_in_ms(3);
        }),
        spawn_result(|b| {
            b.set_user_time_in_ms(4);
        }),
    ]);
    assert_eq!(
        action_result.cumulative_command_execution_cpu_time_in_ms(),
        9
    );
    assert_eq!(
        action_result.cumulative_command_execution_user_time_in_ms(),
        9
    );
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ActionResultTest.java:172 ActionResultTest.testCumulativeCommandExecutionTime_manySpawnResults_butOnlySystemTime
#[test]
fn test_cumulative_command_execution_time_many_spawn_results_but_only_system_time() {
    let action_result = ActionResult::create(vec![
        spawn_result(|b| {
            b.set_system_time_in_ms(33);
        }),
        spawn_result(|b| {
            b.set_system_time_in_ms(7);
        }),
        spawn_result(|b| {
            b.set_system_time_in_ms(2);
        }),
    ]);
    assert_eq!(
        action_result.cumulative_command_execution_cpu_time_in_ms(),
        42
    );

    assert_eq!(
        action_result.cumulative_command_execution_system_time_in_ms(),
        42
    );
}
