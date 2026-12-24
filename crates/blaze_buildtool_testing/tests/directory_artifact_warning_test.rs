//! Port of `DirectoryArtifactWarningTest`
//! (src/test/java/com/google/devtools/build/lib/buildtool/DirectoryArtifactWarningTest.java): warnings and errors for an artifact that is a directory.
//!
//! Java's java_test runs this class with `-DBAZEL_TRACK_SOURCE_DIRECTORIES=0`
//! (src/test/java/com/google/devtools/build/lib/buildtool/BUILD:188), so a source directory is not
//! tracked and an input that is one draws the warning. The flag is fixed once per process, so this
//! file is a test binary of its own and every test sets the flag before its first build.
//!
//! PORT: Java asserts the class of the exception `buildTarget` throws (`BuildFailedException`);
//! here the command's exit code (`BUILD_FAILURE`).

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_events::EventKind;
use blaze_runtime::command::BlazeCommandResult;
use blaze_sky_exec::recursive_filesystem_traversal_function::TrackSourceDirectoriesFlag;
use blaze_util::exit_code::ExitCode;

/// The fixture with the JVM flag of the class's java_test: `BAZEL_TRACK_SOURCE_DIRECTORIES=0`.
/// The first test to get here sets the process's system properties from that flag; the others
/// find them set from the same flag.
fn set_up() -> BuildIntegrationTestCase {
    blaze_util::system_properties::init_from_jvm_flags(&[
        "-DBAZEL_TRACK_SOURCE_DIRECTORIES=0".to_owned()
    ]);
    assert!(
        !TrackSourceDirectoriesFlag::track_source_directories(),
        "the flag was fixed before this binary set it"
    );
    BuildIntegrationTestCase::new()
}

/// `assertThrows(BuildFailedException.class, () -> buildTarget(..))` (see the module note).
fn assert_build_failed(result: &BlazeCommandResult) {
    assert_eq!(
        result.get_exit_code(),
        ExitCode::BUILD_FAILURE,
        "{:?}",
        result.get_failure_detail()
    );
}

/// `events.assertContainsError(expected)` / `assertContainsWarning(expected)`: an event of that
/// kind whose message contains `expected`.
fn assert_contains(t: &BuildIntegrationTestCase, kind: EventKind, expected: &str) {
    let events = t.events();
    assert!(
        events
            .iter()
            .any(|e| e.get_kind() == kind && e.get_message().contains(expected)),
        "no {kind:?} event containing {expected:?} among {:?}",
        events
            .iter()
            .map(|e| (e.get_kind(), e.get_message()))
            .collect::<Vec<_>>()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/DirectoryArtifactWarningTest.java:30 DirectoryArtifactWarningTest.setupGenruleWithOutputArtifactDirectory
fn setup_genrule_with_output_artifact_directory(t: &BuildIntegrationTestCase) {
    t.write(
        "x/BUILD",
        &[
            "genrule(",
            "    name = \"x\",",
            "    srcs = [],",
            "    outs = [\"dir\"],",
            "    cmd = \"mkdir $(location dir)\",",
            ")",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/DirectoryArtifactWarningTest.java:44 DirectoryArtifactWarningTest.testOutputArtifactDirectoryError_forGenrule
#[test]
fn test_output_artifact_directory_error_for_genrule() {
    let mut t = set_up();
    setup_genrule_with_output_artifact_directory(&t);

    let result = t.build_target(&["//x"]).clone();
    assert_build_failed(&result);

    assert_contains(
        &t,
        EventKind::Error,
        "output 'x/dir' of //x:x is a directory but was not declared as such",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/DirectoryArtifactWarningTest.java:53 DirectoryArtifactWarningTest.setupStarlarkRuleWithOutputArtifactDirectory
fn setup_starlark_rule_with_output_artifact_directory(t: &BuildIntegrationTestCase) {
    t.write(
        "x/defs.bzl",
        &[
            "def _impl(ctx):",
            "    ctx.actions.run_shell(",
            "        outputs = [ctx.outputs.out],",
            "        command = \"mkdir %s\" % ctx.outputs.out.path,",
            "    )",
            "",
            "my_rule = rule(",
            "    implementation = _impl,",
            "    attrs = {",
            "        \"out\": attr.output(),",
            "    },",
            ")",
        ],
    );
    t.write(
        "x/BUILD",
        &[
            "load(\"defs.bzl\", \"my_rule\")",
            "",
            "my_rule(",
            "    name = \"x\",",
            "    out = \"dir\",",
            ")",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/DirectoryArtifactWarningTest.java:83 DirectoryArtifactWarningTest.testOutputArtifactDirectoryError_forStarlarkRule
#[test]
fn test_output_artifact_directory_error_for_starlark_rule() {
    let mut t = set_up();
    setup_starlark_rule_with_output_artifact_directory(&t);

    let result = t.build_target(&["//x"]).clone();
    assert_build_failed(&result);

    assert_contains(
        &t,
        EventKind::Error,
        "output 'x/dir' of //x:x is a directory but was not declared as such",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/DirectoryArtifactWarningTest.java:93 DirectoryArtifactWarningTest.testInputArtifactDirectoryWarning_forGenrule
#[test]
fn test_input_artifact_directory_warning_for_genrule() {
    let mut t = set_up();
    t.write(
        "x/BUILD",
        &[
            "genrule(",
            "    name = \"x\",",
            "    srcs = [\"dir\"],",
            "    outs = [\"out\"],",
            "    cmd = \"touch $(location out)\",",
            ")",
        ],
    );
    t.write("x/dir/empty", &[]);

    let result = t.build_target(&["//x"]).clone();
    assert!(result.is_success(), "{:?}", result.get_failure_detail());

    assert_contains(
        &t,
        EventKind::Warning,
        "input 'x/dir' of //x:x is a directory; dependency checking of directories is unsound",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/DirectoryArtifactWarningTest.java:114 DirectoryArtifactWarningTest.testInputArtifactDirectoryWarning_forStarlarkRule
#[test]
fn test_input_artifact_directory_warning_for_starlark_rule() {
    let mut t = set_up();
    t.write(
        "x/defs.bzl",
        &[
            "def _impl(ctx):",
            "    ctx.actions.run_shell(",
            "        inputs = [ctx.file.src],",
            "        outputs = [ctx.outputs.out],",
            "        command = \"touch %s\" % ctx.outputs.out.path,",
            "    )",
            "",
            "my_rule = rule(",
            "    implementation = _impl,",
            "    attrs = {",
            "        \"src\": attr.label(allow_single_file = True),",
            "        \"out\": attr.output(),",
            "    },",
            ")",
        ],
    );
    t.write(
        "x/BUILD",
        &[
            "load(\"defs.bzl\", \"my_rule\")",
            "",
            "my_rule(",
            "    name = \"x\",",
            "    src = \"dir\",",
            "    out = \"out\",",
            ")",
        ],
    );
    t.write("x/dir/empty", &[]);

    let result = t.build_target(&["//x"]).clone();
    assert!(result.is_success(), "{:?}", result.get_failure_detail());

    assert_contains(
        &t,
        EventKind::Warning,
        "input 'x/dir' of //x:x is a directory; dependency checking of directories is unsound",
    );
}
