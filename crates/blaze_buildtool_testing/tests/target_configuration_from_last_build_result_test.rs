//! `BuildIntegrationTestCase.getTargetConfigurationFromLastBuildResult`: the top-level
//! configuration of the last build (`runtimeWrapper.getConfiguration()`).
//!
//! PORT: no JUnit test of the method at the pin. The contract comes from its `@Nullable // Null if
//! no build has been run`, from `BlazeRuntimeWrapper.executeBuild` (`configuration =
//! lastResult.getBuildConfiguration()` after each build; `executeNonBuildCommand` leaves it), and
//! from `RewindingTestsHelper.getExecPath`, which runs a null build to get one. The expected output
//! directory comes from the oracle: `build` with no targets and then `info execution_root
//! bazel-bin`, both with this fixture's default options, in a workspace whose `MODULE.bazel` depends
//! on `platforms` 1.0.0 (probe `~/.cache/blaze/work/exec-6/od.sh`, output `od-bazel.txt`
//! 2026-12-13: the null build succeeds and `bazel-bin` is `<execution_root>/bazel-out/k8-fastbuild/bin`).

use blaze_buildtool_testing::BuildIntegrationTestCase;

fn output_directory_exec_path(test_case: &BuildIntegrationTestCase) -> Option<String> {
    test_case
        .get_target_configuration_from_last_build_result()
        .map(|configuration| {
            configuration
                .get_output_directory(&blaze_cmdline::repository_name::MAIN)
                .get_exec_path()
                .get_path_string()
                .to_owned()
        })
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:814 BuildIntegrationTestCase.getTargetConfigurationFromLastBuildResult
#[test]
fn null_before_any_build_and_set_by_a_null_build() {
    let mut test_case = BuildIntegrationTestCase::new();
    assert_eq!(output_directory_exec_path(&test_case), None);

    let result = test_case.build_target(&[]);
    assert!(
        result.is_success(),
        "null build failed: {:?}",
        result.get_failure_detail()
    );
    assert_eq!(
        output_directory_exec_path(&test_case).as_deref(),
        Some("bazel-out/k8-fastbuild")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BlazeRuntimeWrapper.java:549 BlazeRuntimeWrapper.executeBuild
#[test]
fn a_command_that_does_not_build_leaves_the_configuration() {
    let mut test_case = BuildIntegrationTestCase::new();
    let result = test_case.build_target(&[]);
    assert!(
        result.is_success(),
        "null build failed: {:?}",
        result.get_failure_detail()
    );
    let configuration = test_case
        .get_target_configuration_from_last_build_result()
        .expect("configuration of the null build");

    let result = test_case.run_command("info", &["execution_root"]);
    assert!(
        result.is_success(),
        "info failed: {:?}",
        result.get_failure_detail()
    );
    let after = test_case
        .get_target_configuration_from_last_build_result()
        .expect("configuration after info");
    assert!(std::sync::Arc::ptr_eq(&configuration, &after));
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BlazeRuntimeWrapper.java:549 BlazeRuntimeWrapper.executeBuild
#[test]
fn a_build_that_fails_before_analysis_leaves_no_configuration() {
    let mut test_case = BuildIntegrationTestCase::new();
    let result = test_case.build_target(&[]);
    assert!(
        result.is_success(),
        "null build failed: {:?}",
        result.get_failure_detail()
    );
    assert!(
        test_case
            .get_target_configuration_from_last_build_result()
            .is_some()
    );

    // The target pattern names a package that does not exist: the build ends in loading, before
    // BuildTool sets the result's configuration.
    let result = test_case.build_target(&["//no/such/package:target"]);
    assert!(
        !result.is_success(),
        "the build of a missing package passed"
    );
    assert_eq!(output_directory_exec_path(&test_case), None);
}
