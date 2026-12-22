//! Port of `src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java`
//! (a `BuildViewTestCase`). The cases not ported yet are ignored placeholders with their names.

use std::sync::Arc;

use blaze_actions::actions::runfiles_tree::RunfilesMapping;
use blaze_actions::actions::runfiles_tree_action::RunfilesTreeAction;
use blaze_actions::{Action, ActionKeyContext, Artifact};
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_analysis::test::test_provider::TestProvider;
use blaze_analysis::test::test_runner_action::TestRunnerAction;
use blaze_optdefs::common::test_timeout::TestTimeout;
use blaze_shell::util::os::OS;

use blaze_analysis::aspect_value::AspectValue;
use blaze_starlark::depset::Depset;
use blaze_starlark::structs::StarlarkInfo;

use crate::testing::{BuildViewTestCase, assert_contains_exactly};

/// The fixture with Java's `@Before createBuildFile`.
///
/// PORT: `analysisMock.pySupport().setup(mockToolsConfig)` is not called: no ported case uses
/// the Python rules.
// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:62 TestActionBuilderTest.createBuildFile
fn set_up() -> BuildViewTestCase {
    let t = BuildViewTestCase::new();
    t.scratch.file(
        "tests/BUILD",
        &[
            "load('//test_defs:foo_test.bzl', 'foo_test')",
            "load('//test_defs:foo_binary.bzl', 'foo_binary')",
            "load('//test_defs:foo_library.bzl', 'foo_library')",
            "foo_test(name = 'small_test_1',",
            "        srcs = ['small_test_1.py'],",
            "        data = [':xUnit'],",
            "        size = 'small',",
            "        tags = ['tag1'])",
            "",
            "foo_test(name = 'small_test_2',",
            "        srcs = ['small_test_2.sh'],",
            "        size = 'small',",
            "        tags = ['tag2'])",
            "",
            "foo_test(name = 'large_test_1',",
            "        srcs = ['large_test_1.sh'],",
            "        data = [':xUnit'],",
            "        size = 'large',",
            "        tags = ['tag1'])",
            "",
            "foo_binary(name = 'notest',",
            "        srcs = ['notest.py'])",
            "foo_library(name = 'xUnit')",
            "",
            "test_suite(name = 'smallTests', tags=['small'])",
        ],
    );
    t
}

/// `getTestStatusArtifacts(label)`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:1037 TestActionBuilderTest.getTestStatusArtifacts
fn get_test_status_artifacts(t: &mut BuildViewTestCase, label: &str) -> Vec<Artifact> {
    let target: ConfiguredTarget = t
        .get_configured_target(label)
        .unwrap_or_else(|| panic!("no configured target {label}"));
    TestProvider::get_test_status_artifacts(&target)
}

/// `assertSharded(testRule, expectSharding)`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:94 TestActionBuilderTest.assertSharded
fn assert_sharded(t: &mut BuildViewTestCase, label: &str, expect_sharding: usize) {
    let test_status_list = get_test_status_artifacts(t, label);
    if expect_sharding == 0 {
        assert_eq!(test_status_list.len(), 1, "getOnlyElement");
        let action = test_runner_action(t, &test_status_list[0]);
        let action = as_test_runner_action(&action);
        assert!(!action.is_sharded());
        assert_eq!(action.get_execution_settings().get_total_shards(), 0);
        assert_eq!(action.get_shard_num(), 0);
        return;
    }

    let total_shards = test_status_list.len();
    let mut shard_numbers: std::collections::BTreeSet<i32> = std::collections::BTreeSet::new();
    for test_result in &test_status_list {
        let action = test_runner_action(t, test_result);
        let action = as_test_runner_action(&action);
        assert!(action.is_sharded());
        assert_eq!(
            action.get_execution_settings().get_total_shards(),
            total_shards as i32
        );
        let expected_suffix = format!(
            "shard_{}_of_{}/test.log",
            action.get_shard_num() + 1,
            total_shards
        );
        assert!(
            action
                .get_test_log()
                .get_exec_path()
                .get_path_string()
                .ends_with(&expected_suffix),
            "{} ends with {expected_suffix}",
            action.get_test_log().get_exec_path()
        );
        shard_numbers.insert(action.get_shard_num());
    }
    assert_eq!(shard_numbers, sequence_set(0, total_shards as i32));
    assert_eq!(shard_numbers.len(), expect_sharding);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:120 TestActionBuilderTest.sequenceSet
fn sequence_set(start: i32, end: i32) -> std::collections::BTreeSet<i32> {
    assert!(end > start, "Preconditions.checkArgument");
    (start..end).collect()
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:129 TestActionBuilderTest.writeJavaTests
fn write_java_tests(t: &mut BuildViewTestCase) {
    t.scratch.file(
        "javatests/jt/BUILD",
        &[
            r#"load("@rules_java//java:defs.bzl", "java_test")"#,
            r#"java_test("#,
            r#"    name = "RGT","#,
            r#"    srcs = ["RGT.java"],"#,
            r#")"#,
            r#""#,
            r#"java_test("#,
            r#"    name = "RGT_none","#,
            r#"    srcs = ["RGT.java"],"#,
            r#"    shard_count = 0,"#,
            r#")"#,
            r#""#,
            r#"java_test("#,
            r#"    name = "RGT_many","#,
            r#"    srcs = ["RGT.java"],"#,
            r#"    shard_count = 33,"#,
            r#")"#,
            r#""#,
            r#"java_test("#,
            r#"    name = "RGT_small","#,
            r#"    size = "small","#,
            r#"    srcs = ["RGT.java"],"#,
            r#")"#,
            r#""#,
            r#"java_test("#,
            r#"    name = "NoRunner","#,
            r#"    srcs = ["NoTestRunnerTest.java"],"#,
            r#"    main_class = "NoTestRunnerTest.java","#,
            r#"    use_testrunner = 0,"#,
            r#")"#,
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:547 TestActionBuilderTest.writeLabelCollectionAspect
fn write_label_collection_aspect(t: &mut BuildViewTestCase) {
    t.scratch.file(
        "aspect.bzl",
        &[
            r#"StructImpl = provider(fields = ["labels"])"#,
            r#""#,
            r#"def _impl(target, ctx):"#,
            r#"    print(target.label)"#,
            r#"    transitive = []"#,
            r#"    if hasattr(ctx.rule.attr, "tests"):"#,
            r#"        transitive += [dep[StructImpl].labels for dep in ctx.rule.attr.tests]"#,
            r#"    if hasattr(ctx.rule.attr, "_implicit_tests"):"#,
            r#"        transitive += [dep[StructImpl].labels for dep in ctx.rule.attr._implicit_tests]"#,
            r#"    return [StructImpl(labels = depset([str(target.label)], transitive = transitive))]"#,
            r#""#,
            r#"a = aspect(_impl, attr_aspects = ["tests", "_implicit_tests"])"#,
        ],
    );
}

/// `((Depset) ((StructImpl) aspect.get(key)).getValue("labels")).getSet(String.class).toList()`
/// with `key` the `StructImpl` provider of `//:aspect.bzl`.
fn aspect_labels(aspect: &AspectValue) -> Vec<String> {
    let info =
        BuildViewTestCase::get_starlark_provider_of_aspect(aspect, "//:aspect.bzl", "StructImpl")
            .expect("StructImpl");
    let v = info.value();
    let info = StarlarkInfo::from_value(v)
        .unwrap_or_else(|| panic!("ClassCastException: {v} is not a StructImpl"));
    let labels = info.get_field("labels").expect("labels");
    Depset::from_value(labels)
        .unwrap_or_else(|| panic!("ClassCastException: {labels} is not a Depset"))
        .to_list()
        .unwrap_or_else(|e| panic!("{e}"))
        .into_iter()
        .map(|l| {
            l.unpack_str()
                .unwrap_or_else(|| panic!("TypeException: {l} is not a String"))
                .to_owned()
        })
        .collect()
}

/// The BUILD file of the three aspect cases, with `suite_lines` as the `test_suite`'s.
fn write_suite_build(t: &mut BuildViewTestCase, suite_lines: &[&str]) {
    let mut lines = vec![
        "load('//test_defs:foo_test.bzl', 'foo_test')",
        "foo_test(name = 'test_a',",
        "        srcs = [':a.sh'])",
        "",
        "foo_test(name = 'test_b',",
        "        srcs = [':b.sh'])",
        "",
    ];
    lines.extend_from_slice(suite_lines);
    t.scratch.file("BUILD", &lines);
}

/// `TestConstants.CONSTRAINTS_PACKAGE_ROOT`.
const CONSTRAINTS_PACKAGE_ROOT: &str = "@platforms//";

/// The `some_test.bzl` of the exec group cases; `with_execution_info` adds
/// `testing.ExecutionInfo({}, exec_group = "custom_group")` and the `custom_group` exec group.
fn write_some_test_bzl(t: &mut BuildViewTestCase, with_execution_info: bool) {
    let mut lines = vec![
        r#"def _some_test_impl(ctx):"#,
        r#"    script = ctx.actions.declare_file(ctx.attr.name + ".sh")"#,
        r#"    ctx.actions.write(script, "shell script goes here", is_executable = True)"#,
        r#"    return ["#,
        r#"        DefaultInfo(executable = script),"#,
    ];
    if with_execution_info {
        lines.push(r#"        testing.ExecutionInfo({}, exec_group = "custom_group"),"#);
    }
    lines.extend_from_slice(&[
        r#"    ]"#,
        r#""#,
        r#"some_test = rule("#,
        r#"    implementation = _some_test_impl,"#,
    ]);
    if with_execution_info {
        lines.push(r#"    exec_groups = {"custom_group": exec_group()},"#);
    }
    lines.extend_from_slice(&[r#"    test = True,"#, r#")"#]);
    t.scratch.file("some_test.bzl", &lines);
}

/// `platform(name, constraint_values = [os:linux, cpu:<cpu>], exec_properties)` lines.
fn platform_lines(name: &str, cpu: &str, exec_properties: Option<&str>) -> Vec<String> {
    let mut lines = vec![
        "platform(".to_owned(),
        format!("    name = '{name}',"),
        "    constraint_values = [".to_owned(),
        format!("        '{CONSTRAINTS_PACKAGE_ROOT}os:linux',"),
        format!("        '{CONSTRAINTS_PACKAGE_ROOT}cpu:{cpu}',"),
        "    ],".to_owned(),
    ];
    if let Some(p) = exec_properties {
        lines.push(format!("    exec_properties = {p},"));
    }
    lines.push(")".to_owned());
    lines
}

fn execution_info_of(t: &mut BuildViewTestCase, label: &str) -> Vec<(String, String)> {
    let test_status_list = get_test_status_artifacts(t, label);
    let test_action = test_runner_action(t, &test_status_list[0]);
    test_action.get_execution_info().into_iter().collect()
}

fn entries(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

/// The BUILD file of the two parameterised exec platform cases (Java's text block formatted with
/// `TestConstants.CONSTRAINTS_PACKAGE_ROOT`).
fn write_exec_platforms_build(t: &mut BuildViewTestCase) {
    let root = CONSTRAINTS_PACKAGE_ROOT;
    let lines: Vec<String> = vec![
        "load(':some_test.bzl', 'some_test')".to_owned(),
        r#"constraint_setting(name = "exec")"#.to_owned(),
        r#"constraint_value("#.to_owned(),
        r#"    name = "is_exec","#.to_owned(),
        r#"    constraint_setting = ":exec","#.to_owned(),
        r#")"#.to_owned(),
        "".to_owned(),
        "[".to_owned(),
        "    platform(".to_owned(),
        r#"        name = "{}_{}_target".format(os, cpu),"#.to_owned(),
        "        constraint_values = [".to_owned(),
        format!(r#"            "{root}os:" + os,"#),
        format!(r#"            "{root}cpu:" + cpu,"#),
        "        ],".to_owned(),
        "    )".to_owned(),
        r#"    for os in ["linux", "macos"]"#.to_owned(),
        r#"    for cpu in ["x86_64", "aarch64"]"#.to_owned(),
        "]".to_owned(),
        "".to_owned(),
        "[".to_owned(),
        "    platform(".to_owned(),
        r#"        name = "{}_{}_exec".format(os, cpu),"#.to_owned(),
        "        constraint_values = [".to_owned(),
        format!(r#"            "{root}os:" + os,"#),
        format!(r#"            "{root}cpu:" + cpu,"#),
        r#"            ":is_exec","#.to_owned(),
        "        ],".to_owned(),
        "        exec_properties = {".to_owned(),
        r#"            "os": os,"#.to_owned(),
        r#"            "cpu": cpu,"#.to_owned(),
        "        },".to_owned(),
        "    )".to_owned(),
        r#"    for os in ["linux", "macos"]"#.to_owned(),
        r#"    for cpu in ["x86_64", "aarch64"]"#.to_owned(),
        "]".to_owned(),
        "".to_owned(),
        r#"some_test(name = "some_test")"#.to_owned(),
    ];
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    t.scratch.file("BUILD", &lines);
}

const EXTRA_EXECUTION_PLATFORMS: &str = "--extra_execution_platforms=//:linux_x86_64_exec,//:linux_aarch64_exec,//:macos_x86_64_exec,//:macos_aarch64_exec";

/// The action of `//:some_test` and its execution platform's label and exec properties.
fn some_test_platform(
    t: &mut BuildViewTestCase,
) -> (Arc<dyn Action>, String, Vec<(String, String)>) {
    let test_status_list = get_test_status_artifacts(t, "//:some_test");
    let test_action = test_runner_action(t, &test_status_list[0]);
    let platform = test_action
        .get_execution_platform()
        .expect("execution platform")
        .label()
        .to_string();
    let mut exec_properties: Vec<(String, String)> =
        test_action.get_exec_properties().into_iter().collect();
    exec_properties.sort();
    (test_action, platform, exec_properties)
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:599 TestActionBuilderTest.testFirstExecPlatformWithLegacyTestToolchain
fn first_exec_platform_with_legacy_test_toolchain(target_os: &str, target_cpu: &str) {
    let mut t = set_up();
    write_some_test_bzl(&mut t, false);
    write_exec_platforms_build(&mut t);
    let platforms = format!("--platforms=//:{target_os}_{target_cpu}_target");
    t.use_configuration(&[
        // TestConstants.TOOLS_REPOSITORY.getCanonicalForm() is @@bazel_tools.
        "--no@@bazel_tools//tools/test:incompatible_use_default_test_toolchain",
        &platforms,
        EXTRA_EXECUTION_PLATFORMS,
    ]);
    let (_, platform, exec_properties) = some_test_platform(&mut t);
    assert_eq!(platform, "//:linux_x86_64_exec");
    assert_eq!(
        exec_properties,
        entries(&[("cpu", "x86_64"), ("os", "linux")])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:678 TestActionBuilderTest.testExecPlatformMatchesTargetConstraintsWithDefaultTestToolchain
fn exec_platform_matches_target_constraints_with_default_test_toolchain(
    target_os: &str,
    target_cpu: &str,
) {
    let mut t = set_up();
    write_some_test_bzl(&mut t, false);
    write_exec_platforms_build(&mut t);
    let platforms = format!("--platforms=//:{target_os}_{target_cpu}_target");
    t.use_configuration(&[
        "--@@bazel_tools//tools/test:incompatible_use_default_test_toolchain",
        &platforms,
        EXTRA_EXECUTION_PLATFORMS,
    ]);
    let (_, platform, exec_properties) = some_test_platform(&mut t);
    assert_eq!(platform, format!("//:{target_os}_{target_cpu}_exec"));
    assert_eq!(
        exec_properties,
        entries(&[("cpu", target_cpu), ("os", target_os)])
    );
}

/// `(TestRunnerAction) getGeneratingAction(artifact)`.
fn test_runner_action(t: &mut BuildViewTestCase, artifact: &Artifact) -> Arc<dyn Action> {
    let action = t
        .get_generating_action(artifact)
        .unwrap_or_else(|| panic!("no generating action of {artifact}"));
    assert!(
        action.as_any().is::<TestRunnerAction>(),
        "ClassCastException: {} is not a TestRunnerAction",
        action.get_mnemonic()
    );
    action
}

fn as_test_runner_action(action: &Arc<dyn Action>) -> &TestRunnerAction {
    action
        .as_any()
        .downcast_ref::<TestRunnerAction>()
        .expect("TestRunnerAction")
}

/// `getShardRunfilesMappings(label)`: for each shard's test status artifact, the mapping of the
/// runfiles tree of its `TestRunnerAction` (through the tree artifact's `RunfilesTreeAction`).
// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:166 TestActionBuilderTest.getShardRunfilesMappings
fn get_shard_runfiles_mappings(
    t: &mut BuildViewTestCase,
    label: &str,
) -> Vec<Arc<RunfilesMapping>> {
    get_test_status_artifacts(t, label)
        .iter()
        .map(|status| {
            let action = test_runner_action(t, status);
            let tree_artifact = as_test_runner_action(&action).get_runfiles_tree().clone();
            let tree_action = t
                .get_generating_action(&tree_artifact)
                .unwrap_or_else(|| panic!("no generating action of {tree_artifact}"));
            let tree_action = tree_action
                .as_any()
                .downcast_ref::<RunfilesTreeAction>()
                .expect("ClassCastException: not a RunfilesTreeAction");
            tree_action.get_runfiles_tree().get_mapping()
        })
        .collect()
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:178 TestActionBuilderTest.testRunfilesMappingCached
#[test]
fn test_runfiles_mapping_cached() {
    let mut t = set_up();
    t.scratch.file(
        "a/BUILD",
        &[r#"load("@rules_java//java:defs.bzl", "java_test")
load('//test_defs:foo_test.bzl', 'foo_test')
foo_test(
    name = "sh",
    srcs = ["a.sh"],
    shard_count = 2,
)

java_test(
    name = "java",
    srcs = ["Java.java"],
    shard_count = 2,
)
"#],
    );

    let sh_mappings = get_shard_runfiles_mappings(&mut t, "//a:sh");
    assert_eq!(sh_mappings.len(), 2);
    assert!(
        Arc::ptr_eq(&sh_mappings[0], &sh_mappings[1]),
        "expected the two shards of //a:sh to share one runfiles mapping"
    );

    let java_mappings = get_shard_runfiles_mappings(&mut t, "//a:java");
    assert_eq!(java_mappings.len(), 2);
    assert!(
        Arc::ptr_eq(&java_mappings[0], &java_mappings[1]),
        "expected the two shards of //a:java to share one runfiles mapping"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:207 TestActionBuilderTest.testSharding
#[test]
fn test_sharding() {
    let mut t = set_up();
    t.use_configuration(&["--test_sharding_strategy=explicit"]);

    assert_sharded(&mut t, "//tests:small_test_1", 0);
    assert_sharded(&mut t, "//tests:large_test_1", 0);

    write_java_tests(&mut t);
    assert_sharded(&mut t, "//javatests/jt:NoRunner", 0);
    assert_sharded(&mut t, "//javatests/jt:RGT", 0);
    assert_sharded(&mut t, "//javatests/jt:RGT_small", 0);
    assert_sharded(&mut t, "//javatests/jt:RGT_none", 0);

    // Has an explicit "shard_count" attribute.
    assert_sharded(&mut t, "//javatests/jt:RGT_many", 33);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:224 TestActionBuilderTest.testShardingDisabled
#[test]
fn test_sharding_disabled() {
    let mut t = set_up();
    t.use_configuration(&["--test_sharding_strategy=disabled"]);

    assert_sharded(&mut t, "//tests:small_test_1", 0);
    assert_sharded(&mut t, "//tests:large_test_1", 0);

    write_java_tests(&mut t);
    assert_sharded(&mut t, "//javatests/jt:NoRunner", 0);
    assert_sharded(&mut t, "//javatests/jt:RGT", 0);
    assert_sharded(&mut t, "//javatests/jt:RGT_small", 0);
    assert_sharded(&mut t, "//javatests/jt:RGT_none", 0);

    // Has an explicit "shard_count" attribute.
    assert_sharded(&mut t, "//javatests/jt:RGT_many", 0);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:241 TestActionBuilderTest.testShardingForced
#[test]
fn test_sharding_forced() {
    let mut t = set_up();
    t.use_configuration(&["--test_sharding_strategy=forced=5"]);

    assert_sharded(&mut t, "//tests:small_test_1", 5);
    assert_sharded(&mut t, "//tests:large_test_1", 5);

    write_java_tests(&mut t);
    assert_sharded(&mut t, "//javatests/jt:NoRunner", 5);
    assert_sharded(&mut t, "//javatests/jt:RGT", 5);
    assert_sharded(&mut t, "//javatests/jt:RGT_small", 5);
    assert_sharded(&mut t, "//javatests/jt:RGT_none", 5);
    assert_sharded(&mut t, "//javatests/jt:RGT_many", 5);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:256 TestActionBuilderTest.testShardingForced_equalValue_equalChecksum
#[test]
fn test_sharding_forced_equal_value_equal_checksum() {
    let mut t = set_up();
    t.use_configuration(&["--test_sharding_strategy=forced=5"]);
    let config1 = t.get_target_configuration();

    // initializeSkyframeExecutor()
    t.invalidate_packages();

    t.use_configuration(&["--test_sharding_strategy=forced=5"]);
    let config2 = t.get_target_configuration();

    assert_eq!(*config2, *config1);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:269 TestActionBuilderTest.testShardingForced_differentValue_differentChecksum
#[test]
fn test_sharding_forced_different_value_different_checksum() {
    let mut t = set_up();
    t.use_configuration(&["--test_sharding_strategy=forced=5"]);
    let config1 = t.get_target_configuration();

    // initializeSkyframeExecutor()
    t.invalidate_packages();

    t.use_configuration(&["--test_sharding_strategy=forced=6"]);
    let config2 = t.get_target_configuration();

    assert_ne!(*config2, *config1);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:282 TestActionBuilderTest.testFlakyAttributeValidation
#[test]
fn test_flaky_attribute_validation() {
    let mut t = set_up();
    t.scratch.file(
        "flaky/BUILD",
        &[
            "load('//test_defs:foo_test.bzl', 'foo_test')",
            "foo_test(",
            "    name = \"good_test\",",
            "    srcs = [\"a.sh\"],",
            ")",
            "",
            "foo_test(",
            "    name = \"flaky_test\",",
            "    srcs = [\"a.sh\"],",
            "    flaky = 1,",
            ")",
        ],
    );
    let statuses = get_test_status_artifacts(&mut t, "//flaky:good_test");
    assert_eq!(statuses.len(), 1, "getOnlyElement");
    let action = test_runner_action(&mut t, &statuses[0]);
    assert!(
        !as_test_runner_action(&action)
            .get_test_properties()
            .is_flaky()
    );

    let statuses = get_test_status_artifacts(&mut t, "//flaky:flaky_test");
    assert_eq!(statuses.len(), 1, "getOnlyElement");
    let action = test_runner_action(&mut t, &statuses[0]);
    assert!(
        as_test_runner_action(&action)
            .get_test_properties()
            .is_flaky()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:310 TestActionBuilderTest.testIllegalBooleanFlakySetting
#[test]
fn test_illegal_boolean_flaky_setting() {
    let mut t = set_up();
    t.check_error(
        "flaky",
        "bad_test",
        "expected one of [False, True, 0, 1]",
        &[
            "load('//test_defs:foo_test.bzl', 'foo_test')",
            "foo_test(name = 'bad_test',",
            "        srcs = ['a.sh'],",
            "        flaky = 2)",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:322 TestActionBuilderTest.testRunsPerTest
#[test]
fn test_runs_per_test() {
    let mut t = set_up();
    t.use_configuration(&["--runs_per_test=2"]);
    let test_status_list = get_test_status_artifacts(&mut t, "//tests:small_test_1");
    assert_eq!(test_status_list.len(), 2);
    let test_status1 = &test_status_list[0];
    let test_status2 = &test_status_list[1];
    assert_ne!(test_status2, test_status1);
    let action1 = test_runner_action(&mut t, test_status1);
    let action2 = test_runner_action(&mut t, test_status2);
    assert!(!Arc::ptr_eq(&action2, &action1));
    assert!(
        test_status1
            .get_root_relative_path()
            .get_path_string()
            .contains("tests/small_test_1/run_1_of_2/test")
    );
    assert!(
        test_status2
            .get_root_relative_path()
            .get_path_string()
            .contains("tests/small_test_1/run_2_of_2/test")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:341 TestActionBuilderTest.testRunsPerTestCanBeOverridden
#[test]
fn test_runs_per_test_can_be_overridden() {
    let mut t = set_up();
    t.use_configuration(&["--runs_per_test=1", "--runs_per_test=2"]);
    let test_status_list = get_test_status_artifacts(&mut t, "//tests:small_test_1");
    assert_eq!(test_status_list.len(), 2);
    let test_status1 = &test_status_list[0];
    let test_status2 = &test_status_list[1];
    assert_ne!(test_status2, test_status1);
    let action1 = test_runner_action(&mut t, test_status1);
    let action2 = test_runner_action(&mut t, test_status2);
    assert!(!Arc::ptr_eq(&action2, &action1));
    assert!(
        test_status1
            .get_root_relative_path()
            .get_path_string()
            .contains("tests/small_test_1/run_1_of_2/test")
    );
    assert!(
        test_status2
            .get_root_relative_path()
            .get_path_string()
            .contains("tests/small_test_1/run_2_of_2/test")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:364 TestActionBuilderTest.testTestTimeoutFlagOverridesTimeoutDefaultsValues
#[test]
fn test_test_timeout_flag_overrides_timeout_defaults_values() {
    let mut t = set_up();
    t.scratch.file(
        "javatests/timeouts/BUILD",
        &[
            r#"load("@rules_java//java:defs.bzl", "java_test")"#,
            r#"java_test("#,
            r#"    name = "small_no_timeout","#,
            r#"    size = "small","#,
            r#"    srcs = [],"#,
            r#")"#,
            r#""#,
            r#"java_test("#,
            r#"    name = "small_with_timeout","#,
            r#"    size = "small","#,
            r#"    timeout = "long","#,
            r#"    srcs = [],"#,
            r#")"#,
        ],
    );
    let test_status_list =
        get_test_status_artifacts(&mut t, "//javatests/timeouts:small_no_timeout");
    let test_action = test_runner_action(&mut t, &test_status_list[0]);
    let timeout = as_test_runner_action(&test_action)
        .get_test_properties()
        .get_timeout()
        .get_timeout_seconds();
    assert_eq!(timeout, TestTimeout::SHORT.get_timeout_seconds());

    let test_status_list =
        get_test_status_artifacts(&mut t, "//javatests/timeouts:small_with_timeout");
    let test_action = test_runner_action(&mut t, &test_status_list[0]);
    let timeout = as_test_runner_action(&test_action)
        .get_test_properties()
        .get_timeout()
        .get_timeout_seconds();
    assert_eq!(timeout, TestTimeout::LONG.get_timeout_seconds());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:396 TestActionBuilderTest.testTimeoutChangesActionKey
#[test]
fn test_timeout_changes_action_key() {
    let mut t = set_up();
    let action_key_context = ActionKeyContext::new();
    t.use_configuration(&["--test_timeout=10"]);
    let statuses = get_test_status_artifacts(&mut t, "//tests:small_test_1");
    assert_eq!(statuses.len(), 1, "getOnlyElement");
    let action1 = test_runner_action(&mut t, &statuses[0]);

    // initializeSkyframeExecutor()
    t.invalidate_packages();

    t.use_configuration(&["--test_timeout=1"]);
    let statuses = get_test_status_artifacts(&mut t, "//tests:small_test_1");
    assert_eq!(statuses.len(), 1, "getOnlyElement");
    let action2 = test_runner_action(&mut t, &statuses[0]);

    let key1 = action1
        .get_key(
            &action_key_context,
            /* input_metadata_provider= */ None,
        )
        .expect("not interrupted");
    let key2 = action2
        .get_key(
            &action_key_context,
            /* input_metadata_provider= */ None,
        )
        .expect("not interrupted");

    assert_ne!(key1, key2);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:414 TestActionBuilderTest.testRunsPerTestWithSharding
#[test]
fn test_runs_per_test_with_sharding() {
    let mut t = set_up();
    t.use_configuration(&["--runs_per_test=2"]);
    t.scratch.file(
        "javatests/jt/BUILD",
        &[
            r#"load("@rules_java//java:defs.bzl", "java_test")"#,
            r#"java_test("#,
            r#"    name = "RGT","#,
            r#"    srcs = ["RGT.java"],"#,
            r#"    shard_count = 10,"#,
            r#")"#,
        ],
    );
    let test_status_list = get_test_status_artifacts(&mut t, "//javatests/jt:RGT");
    assert_eq!(test_status_list.len(), 20);
    let path = |a: &Artifact| a.get_root_relative_path().get_path_string().to_owned();
    assert!(path(&test_status_list[0]).contains("javatests/jt/RGT/shard_1_of_10_run_1_of_2/test"));
    assert!(path(&test_status_list[9]).contains("javatests/jt/RGT/shard_5_of_10_run_2_of_2/test"));
    assert!(path(&test_status_list[10]).contains("javatests/jt/RGT/shard_6_of_10_run_1_of_2/test"));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:444 TestActionBuilderTest.testAspectOverNonExpandingTestSuitesVisitsImplicitTests
#[test]
fn test_aspect_over_non_expanding_test_suites_visits_implicit_tests() {
    let mut t = set_up();
    write_suite_build(&mut t, &["test_suite(name = 'suite'", ")"]);
    write_label_collection_aspect(&mut t);

    t.use_loading_options(&["--noexpand_test_suites"]);
    let analysis_result = t
        .update_with_aspects(&["//:aspect.bzl%a"], &["//:suite"])
        .unwrap_or_else(|e| panic!("{e:?}"));
    let aspects: Vec<_> = analysis_result
        .get_aspects_map()
        .values()
        .cloned()
        .collect();
    assert_eq!(aspects.len(), 1, "getOnlyElement");
    assert_contains_exactly(
        &aspect_labels(&aspects[0]),
        &["@@//:suite", "@@//:test_a", "@@//:test_b"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:478 TestActionBuilderTest.testAspectOverNonExpandingTestSuitesVisitsExplicitTests
#[test]
fn test_aspect_over_non_expanding_test_suites_visits_explicit_tests() {
    let mut t = set_up();
    write_suite_build(
        &mut t,
        &[
            "test_suite(name = 'suite',",
            "           tests = [':test_b']",
            ")",
        ],
    );
    write_label_collection_aspect(&mut t);

    t.use_loading_options(&["--noexpand_test_suites"]);
    let analysis_result = t
        .update_with_aspects(&["//:aspect.bzl%a"], &["//:suite"])
        .unwrap_or_else(|e| panic!("{e:?}"));
    let aspects: Vec<_> = analysis_result
        .get_aspects_map()
        .values()
        .cloned()
        .collect();
    assert_eq!(aspects.len(), 1, "getOnlyElement");
    assert_contains_exactly(&aspect_labels(&aspects[0]), &["@@//:suite", "@@//:test_b"]);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:513 TestActionBuilderTest.testAspectOverExpandingTestSuitesDoesNotVisitSuite
#[test]
fn test_aspect_over_expanding_test_suites_does_not_visit_suite() {
    let mut t = set_up();
    write_suite_build(&mut t, &["test_suite(name = 'suite',", ")"]);
    write_label_collection_aspect(&mut t);

    let analysis_result = t
        .update_with_aspects(&["//:aspect.bzl%a"], &["//:suite"])
        .unwrap_or_else(|e| panic!("{e:?}"));
    let mut labels: Vec<String> = Vec::new();
    for a in analysis_result.get_aspects_map().values() {
        labels.extend(aspect_labels(a));
    }
    assert_contains_exactly(&labels, &["@@//:test_a", "@@//:test_b"]);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:568 TestActionBuilderTest.testIllegalTestSizeAttributeDoesNotCrashTestSuite
#[test]
fn test_illegal_test_size_attribute_does_not_crash_test_suite() {
    let mut t = set_up();
    t.check_error(
        "bad_size",
        "illegal_size_test",
        "In rule 'illegal_size_test', size 'bad' is not a valid size",
        &[
            "load('//test_defs:foo_test.bzl', 'foo_test')",
            "foo_test(name = 'illegal_size_test',",
            "        srcs = ['illegal.sh'],",
            "        size = 'bad')",
            "test_suite(name = 'everything')",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:582 TestActionBuilderTest.testIllegalTestTimeoutAttributeDoesNotCrashTestSuite
#[test]
fn test_illegal_test_timeout_attribute_does_not_crash_test_suite() {
    let mut t = set_up();
    t.check_error(
        "bad_timeout",
        "illegal_timeout_test",
        "In rule 'illegal_timeout_test', timeout 'unreasonable' is not a valid timeout",
        &[
            "load('//test_defs:foo_test.bzl', 'foo_test')",
            "foo_test(name = 'illegal_timeout_test',",
            "        srcs = ['illegal.sh'],",
            "        timeout = 'unreasonable')",
            "test_suite(name = 'everything')",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:599 TestActionBuilderTest.testFirstExecPlatformWithLegacyTestToolchain (targetOs=linux, targetCpu=x86_64)
#[test]
fn test_first_exec_platform_with_legacy_test_toolchain_linux_x86_64() {
    first_exec_platform_with_legacy_test_toolchain("linux", "x86_64");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:599 TestActionBuilderTest.testFirstExecPlatformWithLegacyTestToolchain (targetOs=linux, targetCpu=aarch64)
#[test]
fn test_first_exec_platform_with_legacy_test_toolchain_linux_aarch64() {
    first_exec_platform_with_legacy_test_toolchain("linux", "aarch64");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:599 TestActionBuilderTest.testFirstExecPlatformWithLegacyTestToolchain (targetOs=macos, targetCpu=x86_64)
#[test]
fn test_first_exec_platform_with_legacy_test_toolchain_macos_x86_64() {
    first_exec_platform_with_legacy_test_toolchain("macos", "x86_64");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:599 TestActionBuilderTest.testFirstExecPlatformWithLegacyTestToolchain (targetOs=macos, targetCpu=aarch64)
#[test]
fn test_first_exec_platform_with_legacy_test_toolchain_macos_aarch64() {
    first_exec_platform_with_legacy_test_toolchain("macos", "aarch64");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:678 TestActionBuilderTest.testExecPlatformMatchesTargetConstraintsWithDefaultTestToolchain (targetOs=linux, targetCpu=x86_64)
#[test]
fn test_exec_platform_matches_target_constraints_with_default_test_toolchain_linux_x86_64() {
    exec_platform_matches_target_constraints_with_default_test_toolchain("linux", "x86_64");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:678 TestActionBuilderTest.testExecPlatformMatchesTargetConstraintsWithDefaultTestToolchain (targetOs=linux, targetCpu=aarch64)
#[test]
fn test_exec_platform_matches_target_constraints_with_default_test_toolchain_linux_aarch64() {
    exec_platform_matches_target_constraints_with_default_test_toolchain("linux", "aarch64");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:678 TestActionBuilderTest.testExecPlatformMatchesTargetConstraintsWithDefaultTestToolchain (targetOs=macos, targetCpu=x86_64)
#[test]
fn test_exec_platform_matches_target_constraints_with_default_test_toolchain_macos_x86_64() {
    exec_platform_matches_target_constraints_with_default_test_toolchain("macos", "x86_64");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:678 TestActionBuilderTest.testExecPlatformMatchesTargetConstraintsWithDefaultTestToolchain (targetOs=macos, targetCpu=aarch64)
#[test]
fn test_exec_platform_matches_target_constraints_with_default_test_toolchain_macos_aarch64() {
    exec_platform_matches_target_constraints_with_default_test_toolchain("macos", "aarch64");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:757 TestActionBuilderTest.testNoMatchingExecPlatformWithDefaultTestToolchain
#[test]
fn test_no_matching_exec_platform_with_default_test_toolchain() {
    let mut t = set_up();
    write_some_test_bzl(&mut t, false);
    let root = CONSTRAINTS_PACKAGE_ROOT;
    let lines: Vec<String> = vec![
        "load(':some_test.bzl', 'some_test')".to_owned(),
        r#"constraint_setting(name = "exec")"#.to_owned(),
        r#"constraint_value("#.to_owned(),
        r#"    name = "is_exec","#.to_owned(),
        r#"    constraint_setting = ":exec","#.to_owned(),
        r#")"#.to_owned(),
        "".to_owned(),
        "platform(".to_owned(),
        r#"    name = "linux_x86_64_target","#.to_owned(),
        "    constraint_values = [".to_owned(),
        format!(r#"        "{root}os:linux","#),
        format!(r#"        "{root}cpu:x86_64","#),
        "    ],".to_owned(),
        ")".to_owned(),
        "".to_owned(),
        "platform(".to_owned(),
        r#"    name = "macos_aarch64_exec","#.to_owned(),
        "    constraint_values = [".to_owned(),
        format!(r#"        "{root}os:macos","#),
        format!(r#"        "{root}cpu:aarch64","#),
        r#"        ":is_exec","#.to_owned(),
        "    ],".to_owned(),
        ")".to_owned(),
        "".to_owned(),
        r#"some_test(name = "some_test")"#.to_owned(),
    ];
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    t.scratch.file("BUILD", &lines);
    t.use_configuration(&[
        "--@@bazel_tools//tools/test:incompatible_use_default_test_toolchain",
        "--platforms=//:linux_x86_64_target",
        "--host_platform=//:macos_aarch64_exec",
        "--extra_execution_platforms=//:macos_aarch64_exec",
    ]);
    let (test_action, platform, _) = some_test_platform(&mut t);
    // The test action is created so that the test target can be built, but falls back to the
    // first execution platform and fails when executed.
    assert_eq!(platform, "//:macos_aarch64_exec");
    // Labels are rendered in display form, except for the value of --toolchain_resolution_debug,
    // which is matched against the canonical form. TOOLS_REPOSITORY is @@bazel_tools (not main).
    assert_eq!(
        as_test_runner_action(&test_action).get_unrunnable_reason(),
        Some(
            "No matching toolchain found for type @bazel_tools//tools/test:default_test_toolchain_type, which \
             is required to run tests for target platform //:linux_x86_64_target.\n\
             To debug, rerun with --toolchain_resolution_debug='@@bazel_tools//tools/test:default_test_toolchain_type'"
        )
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:836 TestActionBuilderTest.testOverrideExecGroup
#[test]
fn test_override_exec_group() {
    let mut t = set_up();
    write_some_test_bzl(&mut t, true);
    t.scratch.file(
        "BUILD",
        &[
            "load(':some_test.bzl', 'some_test')",
            "some_test(",
            "    name = 'custom_exec_group_test',",
            "    exec_properties = {'test.key': 'bad', 'custom_group.key': 'good'},",
            ")",
        ],
    );
    // containsExactly on a map: the same entries (the order is not checked).
    let mut info = execution_info_of(&mut t, "//:custom_exec_group_test");
    info.sort();
    assert_eq!(info, entries(&[("key", "good")]));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:875 TestActionBuilderTest.testOverrideTestExecGroup
#[test]
fn test_override_test_exec_group() {
    let mut t = set_up();
    write_some_test_bzl(&mut t, true);
    let mut build: Vec<String> = vec!["load(':some_test.bzl', 'some_test')".to_owned()];
    build.extend(platform_lines("linux_aarch64", "aarch64", None));
    build.extend(
        [
            "some_test(",
            "    name = 'custom_exec_group_test',",
            "    exec_properties = {'test.key': 'bad', 'custom_group.key': 'good'},",
            ")",
        ]
        .map(str::to_owned),
    );
    let build: Vec<&str> = build.iter().map(String::as_str).collect();
    t.scratch.file("BUILD", &build);
    t.use_configuration(&[
        "--use_target_platform_for_tests=true",
        "--platforms=//:linux_aarch64",
    ]);
    let mut info = execution_info_of(&mut t, "//:custom_exec_group_test");
    info.sort();
    assert_eq!(info, entries(&[("key", "good")]));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:917 TestActionBuilderTest.testTargetTestExecGroup
#[test]
fn test_target_test_exec_group() {
    let mut t = set_up();
    write_some_test_bzl(&mut t, false);
    let mut build: Vec<String> = vec!["load(':some_test.bzl', 'some_test')".to_owned()];
    build.extend(platform_lines(
        "linux_x86",
        "x86_64",
        Some("{'keyhost': 'bad'}"),
    ));
    build.extend(platform_lines(
        "linux_aarch64",
        "aarch64",
        Some("{'key2': 'good'}"),
    ));
    build.extend(
        [
            "some_test(",
            "    name = 'exec_group_test',",
            "    exec_properties = {'key': 'bad'},",
            ")",
        ]
        .map(str::to_owned),
    );
    let build: Vec<&str> = build.iter().map(String::as_str).collect();
    t.scratch.file("BUILD", &build);
    t.use_configuration(&[
        "--use_target_platform_for_tests=true",
        "--platforms=//:linux_aarch64",
        "--host_platform=//:linux_x86",
    ]);
    let test_status_list = get_test_status_artifacts(&mut t, "//:exec_group_test");
    let test_action = test_runner_action(&mut t, &test_status_list[0]);
    assert_eq!(
        test_action
            .get_execution_platform()
            .expect("execution platform")
            .label()
            .get_name(),
        "linux_aarch64"
    );

    let mut info: Vec<(String, String)> = test_action.get_execution_info().into_iter().collect();
    info.sort();
    let mut expected = entries(&[("key2", "good")]);
    expected.sort();
    assert_eq!(info, expected);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:972 TestActionBuilderTest.testTargetTestExecGroupInheritance
#[test]
#[ignore = "not applicable (root, 2026-12-04, java-ignored): Java @Ignore: https://github.com/bazelbuild/bazel/issues/17466"]
fn test_target_test_exec_group_inheritance() {
    let mut t = set_up();
    t.use_configuration(&[
        "--use_target_platform_for_tests=true",
        "--platforms=//:linux_aarch64",
        "--host_platform=//:linux_x86",
    ]);
    write_some_test_bzl(&mut t, false);
    let mut build: Vec<String> = vec!["load(':some_test.bzl', 'some_test')".to_owned()];
    let mut linux_x86 = platform_lines("linux_x86", "x86_64", Some("{'keyhost': 'bad'}"));
    // The pinned text indents this line by seven spaces.
    linux_x86[4] = format!("       '{CONSTRAINTS_PACKAGE_ROOT}cpu:x86_64',");
    build.extend(linux_x86);
    build.extend(platform_lines(
        "linux_aarch64",
        "aarch64",
        Some("{'key2': 'good'}"),
    ));
    build.extend(
        [
            "some_test(",
            "    name = 'exec_group_test',",
            "    exec_properties = {'test.key': 'good', 'key': 'bad'},",
            ")",
        ]
        .map(str::to_owned),
    );
    let build: Vec<&str> = build.iter().map(String::as_str).collect();
    t.scratch.file("BUILD", &build);
    let test_status_list = get_test_status_artifacts(&mut t, "//:exec_group_test");
    let test_action = test_runner_action(&mut t, &test_status_list[0]);
    assert_eq!(
        test_action
            .get_execution_platform()
            .expect("execution platform")
            .label()
            .get_name(),
        "linux_aarch64"
    );

    let mut info: Vec<(String, String)> = test_action.get_execution_info().into_iter().collect();
    info.sort();
    let mut expected = entries(&[("key2", "good"), ("key", "good")]);
    expected.sort();
    assert_eq!(info, expected);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:1025 TestActionBuilderTest.testNonExecutableCoverageReportGenerator
#[test]
fn test_non_executable_coverage_report_generator() {
    let mut t = set_up();
    t.use_configuration(&[
        "--coverage_report_generator=//bad_gen:bad_cov_gen",
        "--collect_code_coverage",
    ]);
    t.check_error(
        "bad_gen",
        "some_test",
        "--coverage_report_generator does not refer to an executable target",
        &[
            "load('@rules_cc//cc:cc_test.bzl', 'cc_test')",
            "filegroup(name = 'bad_cov_gen')",
            "cc_test(name = 'some_test')",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:1044 TestActionBuilderTest.testRunUnderConfiguredForTestExecPlatform
#[test]
fn test_run_under_configured_for_test_exec_platform() {
    let mut t = set_up();
    let mut bzl: Vec<String> = [
        "def _some_test_impl(ctx):",
        "    script = ctx.actions.declare_file(ctx.attr.name + \".sh\")",
        "    ctx.actions.run_shell(",
        "        outputs = [script],",
        "        inputs = [],",
        "        command = \"echo 'shell script goes here' > $@\",",
        "    )",
        "    return [",
        "        DefaultInfo(executable = script),",
        "        testing.ExecutionInfo(exec_group = \"alternative_test\"),",
        "    ]",
        "",
        "some_test = rule(",
        "    implementation = _some_test_impl,",
        "    test = True,",
        "    exec_groups = {",
        "        \"test\": exec_group(",
        "            exec_compatible_with = [",
    ]
    .map(str::to_owned)
    .to_vec();
    bzl.push(format!(
        "                \"{CONSTRAINTS_PACKAGE_ROOT}os:linux\","
    ));
    bzl.extend(
        [
            "            ],",
            "        ),",
            "        \"alternative_test\": exec_group(",
            "            exec_compatible_with = [",
        ]
        .map(str::to_owned),
    );
    bzl.push(format!(
        "                \"{CONSTRAINTS_PACKAGE_ROOT}os:android\","
    ));
    bzl.extend(["            ],", "        ),", "    },", ")"].map(str::to_owned));
    let bzl: Vec<&str> = bzl.iter().map(String::as_str).collect();
    t.scratch.file("some_test.bzl", &bzl);

    let mut build: Vec<String> = vec!["load(':some_test.bzl', 'some_test')".to_owned()];
    for os in ["linux", "windows", "macos", "android"] {
        build.extend([
            "platform(".to_owned(),
            format!("    name = \"{os}\","),
            "    constraint_values = [".to_owned(),
            format!("        \"{CONSTRAINTS_PACKAGE_ROOT}os:{os}\","),
            "    ],".to_owned(),
            ")".to_owned(),
        ]);
    }
    build.extend(
        [
            "genrule(",
            "    name = \"run_under_tool\",",
            "    outs = [\"run_under_tool.sh\"],",
            "    cmd = \"echo 'runUnderTool' > $@\",",
            "    executable = True,",
            ")",
            "some_test(",
            "    name = \"some_test\",",
        ]
        .map(str::to_owned),
    );
    build.push(format!(
        "    exec_compatible_with = [\"{CONSTRAINTS_PACKAGE_ROOT}os:macos\"],"
    ));
    build.push(")".to_owned());
    let build: Vec<&str> = build.iter().map(String::as_str).collect();
    t.scratch.file("BUILD", &build);
    t.use_configuration(&[
        "--run_under=//:run_under_tool",
        "--incompatible_bazel_test_exec_run_under",
        "--platforms=//:windows",
        "--host_platform=//:windows",
        "--extra_execution_platforms=//:windows,//:android,//:linux,//:macos",
    ]);

    let executable = t
        .get_executable_of("//:some_test")
        .expect("executable of //:some_test");
    let generate_action = t
        .get_generating_action(&executable)
        .unwrap_or_else(|| panic!("no generating action of {executable}"));
    assert_eq!(
        generate_action
            .get_execution_platform()
            .expect("execution platform")
            .label(),
        &blaze_cmdline::Label::parse_canonical_unchecked("//:macos")
    );

    let test_status = get_test_status_artifacts(&mut t, "//:some_test");
    let test_action = test_runner_action(&mut t, &test_status[0]);
    assert_eq!(
        test_action
            .get_execution_platform()
            .expect("execution platform")
            .label(),
        &blaze_cmdline::Label::parse_canonical_unchecked("//:android")
    );

    let run_under_tool = test_action
        .get_inputs()
        .to_list()
        .iter()
        .find(|artifact| artifact.get_exec_path().get_base_name() == "run_under_tool.sh")
        .cloned()
        .expect("NoSuchElementException: run_under_tool.sh among the test action's inputs");
    // TODO (Java's, TestActionBuilderTest.java:1138-1141): the tool is built for the "test" exec
    // group's platform, not the test action's own.
    let tool_action = t
        .get_generating_action(&run_under_tool)
        .unwrap_or_else(|| panic!("no generating action of {run_under_tool}"));
    let configuration = tool_action
        .get_owner()
        .get_build_configuration_info()
        .as_any()
        .downcast_ref::<blaze_build_config::build_configuration_value::BuildConfigurationValue>()
        .expect("ClassCastException: not a BuildConfigurationValue");
    let platforms: Vec<blaze_cmdline::Label> = configuration
        .get_options()
        .get::<blaze_optdefs::fragment::platform_options::PlatformOptions>()
        .expect("PlatformOptions")
        .platforms
        .iter()
        .map(|l| l.0.clone())
        .collect();
    assert_eq!(
        platforms,
        vec![blaze_cmdline::Label::parse_canonical_unchecked("//:linux")]
    );
}

/// The `some_test.bzl` of the execution OS cases: a `run_shell` executable and a `test` exec
/// group on macOS; `with_execution_info` adds `testing.ExecutionInfo(exec_group =
/// "alternative_test")` and that exec group on Linux.
fn write_execution_os_test_bzl(t: &mut BuildViewTestCase, with_execution_info: bool) {
    let mut lines: Vec<String> = [
        "def _some_test_impl(ctx):",
        "    script = ctx.actions.declare_file(ctx.attr.name + \".sh\")",
        "    ctx.actions.run_shell(",
        "        outputs = [script],",
        "        inputs = [],",
        "        command = \"echo 'shell script goes here' > $@\",",
        "    )",
        "    return [",
        "        DefaultInfo(executable = script),",
    ]
    .map(str::to_owned)
    .to_vec();
    if with_execution_info {
        lines.push("        testing.ExecutionInfo(exec_group = \"alternative_test\"),".to_owned());
    }
    lines.extend(
        [
            "    ]",
            "",
            "some_test = rule(",
            "    implementation = _some_test_impl,",
            "    test = True,",
            "    exec_groups = {",
            "        \"test\": exec_group(",
            "            exec_compatible_with = [",
        ]
        .map(str::to_owned),
    );
    lines.push(format!(
        "                \"{CONSTRAINTS_PACKAGE_ROOT}os:macos\","
    ));
    lines.extend(["            ],", "        ),"].map(str::to_owned));
    if with_execution_info {
        lines.extend(
            [
                "        \"alternative_test\": exec_group(",
                "            exec_compatible_with = [",
            ]
            .map(str::to_owned),
        );
        lines.push(format!(
            "                \"{CONSTRAINTS_PACKAGE_ROOT}os:linux\","
        ));
        lines.extend(["            ],", "        ),"].map(str::to_owned));
    }
    lines.extend(["    },", ")"].map(str::to_owned));
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    t.scratch.file("some_test.bzl", &lines);
}

/// The `BUILD` of the execution OS cases: platforms `linux`, `windows` and `macos`, and
/// `some_test` compatible with Windows execution.
fn write_execution_os_build(t: &mut BuildViewTestCase) {
    let mut lines = vec!["load(':some_test.bzl', 'some_test')".to_owned()];
    for os in ["linux", "windows", "macos"] {
        lines.extend([
            "platform(".to_owned(),
            format!("    name = \"{os}\","),
            "    constraint_values = [".to_owned(),
            format!("        \"{CONSTRAINTS_PACKAGE_ROOT}os:{os}\","),
            "    ],".to_owned(),
            ")".to_owned(),
        ]);
    }
    lines.extend([
        "some_test(".to_owned(),
        "    name = \"some_test\",".to_owned(),
        format!("    exec_compatible_with = [\"{CONSTRAINTS_PACKAGE_ROOT}os:windows\"],"),
        ")".to_owned(),
    ]);
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    t.scratch.file("BUILD", &lines);
}

/// `getExecutionSettings().getExecutionOs()` of the first test action of `//:some_test`.
fn some_test_execution_os(t: &mut BuildViewTestCase) -> OS {
    let test_status = get_test_status_artifacts(t, "//:some_test");
    let action = test_runner_action(t, &test_status[0]);
    as_test_runner_action(&action)
        .get_execution_settings()
        .get_execution_os()
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:1152 TestActionBuilderTest.testCommandLineBuiltForTestExecutionOS
#[test]
fn test_command_line_built_for_test_execution_os() {
    let mut t = set_up();
    write_execution_os_test_bzl(&mut t, false);
    write_execution_os_build(&mut t);
    t.use_configuration(&[
        "--platforms=//:windows",
        "--host_platform=//:windows",
        "--extra_execution_platforms=//:windows,//:linux,//:macos",
    ]);
    assert_eq!(some_test_execution_os(&mut t), OS::Darwin);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TestActionBuilderTest.java:1219 TestActionBuilderTest.testCommandLineBuiltForTestExecutionOS_withExecutionInfo
#[test]
fn test_command_line_built_for_test_execution_os_with_execution_info() {
    let mut t = set_up();
    write_execution_os_test_bzl(&mut t, true);
    write_execution_os_build(&mut t);
    t.use_configuration(&[
        "--platforms=//:windows",
        "--host_platform=//:windows",
        "--extra_execution_platforms=//:windows,//:linux,//:macos",
    ]);
    assert_eq!(some_test_execution_os(&mut t), OS::Linux);
}
