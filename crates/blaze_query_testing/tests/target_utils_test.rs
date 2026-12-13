//! The tests of Java's `TargetUtilsTest` that load BUILD files (`PackageLoadingTestCase`) and are
//! not ported in blaze_sky_loading `src/tests/target_utils_test.rs` (testFilterByTag and
//! testExecutionInfo, on the real `PackageLoadingTestCase`). That harness is private to
//! blaze_sky_loading, so these run on the `BuildViewTestCase` harness, which gives the same
//! `scratch` and `getTarget` over the same mock client (`//test_defs:foo_binary.bzl`,
//! `//test_defs:foo_test.bzl`). getRuleLanguage, which needs no BUILD file, is in
//! `crates/blaze_packages/src/target/target_utils.rs`. TestTargetUtilsTest is ported in
//! blaze_sky_top `src/tests/test_target_utils_test.rs`.

use std::collections::BTreeMap;
use std::sync::Arc;

use blaze_packages::target::Rule;
use blaze_packages::target::Target;
use blaze_packages::target::target_utils::{
    get_execution_info, has_manual_tag, is_exclusive_if_local_test_rule, is_exclusive_test_rule,
    is_local_test_rule, is_test_or_test_suite_rule, is_test_rule,
};
use blaze_sky_top::testing::build_view_test_case::BuildViewTestCase;
use starlark::environment::Module;
use starlark::values::Heap;
use starlark::values::Value;
use starlark::values::dict::AllocDict;

fn get_target(t: &mut BuildViewTestCase, label: &str) -> Target {
    t.get_target(label)
        .unwrap_or_else(|e| panic!("getTarget({label}) failed: {e:?}"))
}

/// `TargetUtils.getExecutionInfo((Rule) target)`.
fn execution_info(target: &Target) -> BTreeMap<String, String> {
    get_execution_info(
        target
            .as_rule()
            .unwrap_or_else(|| panic!("ClassCastException: not a Rule")),
    )
}

/// `containsExactly(k1, v1, k2, v2, ...)`.
fn map(entries: &[(&str, &str)]) -> BTreeMap<String, String> {
    entries
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

/// A one-target `tests/BUILD` (`foo_binary(name = <name>, srcs = ['sh.sh'], tags = <tags>)`)
/// and its rule's `TargetUtils.getExecutionInfo`.
fn execution_info_of_one(name: &str, tags_list: &str) -> BTreeMap<String, String> {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "tests/BUILD",
        &[
            "load('//test_defs:foo_binary.bzl', 'foo_binary')",
            &format!("foo_binary(name = '{name}', srcs=['sh.sh'], tags={tags_list})"),
        ],
    );
    execution_info(&get_target(&mut t, &format!("//tests:{name}")))
}

// Java: src/test/java/com/google/devtools/build/lib/packages/TargetUtilsTest.java:143 TargetUtilsTest.testExecutionInfo_withPrefixSupports
#[test]
fn test_execution_info_with_prefix_supports() {
    assert_eq!(
        execution_info_of_one(
            "with-prefix-supports",
            "['supports-workers', 'supports-whatever', 'my-tag']"
        ),
        map(&[("supports-whatever", ""), ("supports-workers", "")])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/TargetUtilsTest.java:157 TargetUtilsTest.testExecutionInfo_withPrefixDisable
#[test]
fn test_execution_info_with_prefix_disable() {
    assert_eq!(
        execution_info_of_one(
            "with-prefix-disable",
            "['disable-local-prefetch', 'disable-something-else', 'another-tag']"
        ),
        map(&[
            ("disable-local-prefetch", ""),
            ("disable-something-else", "")
        ])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/TargetUtilsTest.java:172 TargetUtilsTest.testExecutionInfo_withPrefixNo
#[test]
fn test_execution_info_with_prefix_no() {
    assert_eq!(
        execution_info_of_one(
            "with-prefix-no",
            "['no-remote-imaginary-flag', 'no-sandbox', 'unknown']"
        ),
        map(&[("no-remote-imaginary-flag", ""), ("no-sandbox", "")])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/TargetUtilsTest.java:186 TargetUtilsTest.testExecutionInfo_withPrefixRequires
#[test]
fn test_execution_info_with_prefix_requires() {
    assert_eq!(
        execution_info_of_one(
            "with-prefix-requires",
            "['requires-network', 'requires-sunlight', 'test-only']"
        ),
        map(&[("requires-network", ""), ("requires-sunlight", "")])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/TargetUtilsTest.java:200 TargetUtilsTest.testExecutionInfo_withPrefixBlock
#[test]
fn test_execution_info_with_prefix_block() {
    assert_eq!(
        execution_info_of_one(
            "with-prefix-block",
            "['block-some-feature', 'block-network', 'wrong-tag']"
        ),
        map(&[("block-network", ""), ("block-some-feature", "")])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/TargetUtilsTest.java:214 TargetUtilsTest.testExecutionInfo_withPrefixCpu
#[test]
fn test_execution_info_with_prefix_cpu() {
    assert_eq!(
        execution_info_of_one("with-prefix-cpu", "['cpu:123', 'wrong-tag']"),
        map(&[("cpu:123", "")])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/TargetUtilsTest.java:227 TargetUtilsTest.testExecutionInfo_withLocalTag
#[test]
fn test_execution_info_with_local_tag() {
    assert_eq!(
        execution_info_of_one("with-local-tag", "['local', 'some-tag']"),
        map(&[("local", "")])
    );
}

const FILTERED_EXECUTION_INFO_GAP: &str = "needs TargetUtils.getFilteredExecutionInfo public: Blaze \
     has it as pub(crate) blaze_analysis starlark/util.rs:303 (PORT: move to blaze_packages \
     target_utils.rs); sent to root";

/// `TargetUtils.getFilteredExecutionInfo(executionRequirementsUnchecked, rule,
/// allowTagsPropagation)`. Not reachable from here yet (see [`FILTERED_EXECUTION_INFO_GAP`]); the
/// tests that call it are ignored.
// Java: com/google/devtools/build/lib/packages/TargetUtils.java:285 TargetUtils.getFilteredExecutionInfo
fn get_filtered_execution_info(
    execution_requirements_unchecked: Option<Value>,
    rule: &Rule,
    allow_tags_propagation: bool,
) -> starlark::Result<BTreeMap<String, String>> {
    let _ = (
        execution_requirements_unchecked,
        rule,
        allow_tags_propagation,
    );
    blaze_util::unported!(
        "TargetUtils.getFilteredExecutionInfo",
        "{FILTERED_EXECUTION_INFO_GAP}"
    )
}

/// A one-target `tests/BUILD` with `foo_binary(name = <name>, srcs = ['sh.sh'] <extra>)` and its
/// rule.
fn one_rule(name: &str, extra: &str) -> Arc<Rule> {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "tests/BUILD",
        &[
            "load('//test_defs:foo_binary.bzl', 'foo_binary')",
            &format!("foo_binary(name = '{name}', srcs=['sh.sh']{extra})"),
        ],
    );
    get_target(&mut t, &format!("//tests:{name}"))
        .as_rule()
        .unwrap_or_else(|| panic!("ClassCastException: not a Rule"))
        .clone()
}

/// `Dict.<String, String>builder().put(k, v)...buildImmutable()`, on `heap`.
fn dict<'v>(heap: Heap<'v>, entries: &[(&str, &str)]) -> Value<'v> {
    heap.alloc(AllocDict(entries.iter().map(|(k, v)| (*k, *v))))
}

// Java: src/test/java/com/google/devtools/build/lib/packages/TargetUtilsTest.java:240 TargetUtilsTest.testFilteredExecutionInfo_fromUncheckedExecRequirements
#[test]
#[ignore = "needs TargetUtils.getFilteredExecutionInfo public (pub(crate) in blaze_analysis starlark/util.rs:303; sent to root)"]
fn test_filtered_execution_info_from_unchecked_exec_requirements() {
    let no_tag = one_rule("no-tag", "");
    Module::with_temp_heap(|module| {
        let heap = module.heap();
        let exec_info = get_filtered_execution_info(
            Some(dict(heap, &[("supports-worker", "1")])),
            &no_tag,
            /* allowTagsPropagation */ true,
        )
        .unwrap();
        assert_eq!(exec_info, map(&[("supports-worker", "1")]));

        let exec_info = get_filtered_execution_info(
            Some(dict(heap, &[("some-custom-tag", "1"), ("no-cache", "1")])),
            &no_tag,
            /* allowTagsPropagation */ true,
        )
        .unwrap();
        assert_eq!(exec_info, map(&[("no-cache", "1")]));
    });
}

// Java: src/test/java/com/google/devtools/build/lib/packages/TargetUtilsTest.java:267 TargetUtilsTest.testFilteredExecutionInfo_fromUncheckedExecRequirements_withWorkerKeyMnemonic
#[test]
#[ignore = "needs TargetUtils.getFilteredExecutionInfo public (pub(crate) in blaze_analysis starlark/util.rs:303; sent to root)"]
fn test_filtered_execution_info_from_unchecked_exec_requirements_with_worker_key_mnemonic() {
    let no_tag = one_rule("no-tag", "");
    Module::with_temp_heap(|module| {
        let heap = module.heap();
        let exec_info = get_filtered_execution_info(
            Some(dict(
                heap,
                &[
                    ("supports-workers", "1"),
                    ("worker-key-mnemonic", "MyMnemonic"),
                ],
            )),
            &no_tag,
            /* allowTagsPropagation */ true,
        )
        .unwrap();
        assert_eq!(
            exec_info,
            map(&[
                ("supports-workers", "1"),
                ("worker-key-mnemonic", "MyMnemonic")
            ])
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/packages/TargetUtilsTest.java:289 TargetUtilsTest.testFilteredExecutionInfo
#[test]
#[ignore = "needs TargetUtils.getFilteredExecutionInfo public (pub(crate) in blaze_analysis starlark/util.rs:303; sent to root)"]
fn test_filtered_execution_info() {
    let tag1 = one_rule("tag1", ", tags=['supports-workers', 'no-cache']");
    Module::with_temp_heap(|module| {
        let heap = module.heap();
        let execution_requirements_unchecked = dict(heap, &[("no-remote", "1")]);
        let exec_info = get_filtered_execution_info(
            Some(execution_requirements_unchecked),
            &tag1,
            /* allowTagsPropagation */ true,
        )
        .unwrap();
        assert_eq!(
            exec_info,
            map(&[
                ("no-cache", ""),
                ("supports-workers", ""),
                ("no-remote", "1")
            ])
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/packages/TargetUtilsTest.java:306 TargetUtilsTest.testFilteredExecutionInfo_withDuplicateTags
#[test]
#[ignore = "needs TargetUtils.getFilteredExecutionInfo public (pub(crate) in blaze_analysis starlark/util.rs:303; sent to root)"]
fn test_filtered_execution_info_with_duplicate_tags() {
    let tag1 = one_rule("tag1", ", tags=['supports-workers', 'no-cache']");
    Module::with_temp_heap(|module| {
        let heap = module.heap();
        let execution_requirements_unchecked = dict(heap, &[("no-cache", "1")]);
        let exec_info = get_filtered_execution_info(
            Some(execution_requirements_unchecked),
            &tag1,
            /* allowTagsPropagation */ true,
        )
        .unwrap();
        assert_eq!(
            exec_info,
            map(&[("no-cache", "1"), ("supports-workers", "")])
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/packages/TargetUtilsTest.java:323 TargetUtilsTest.testFilteredExecutionInfo_withNullUncheckedExecRequirements
#[test]
#[ignore = "needs TargetUtils.getFilteredExecutionInfo public (pub(crate) in blaze_analysis starlark/util.rs:303; sent to root)"]
fn test_filtered_execution_info_with_null_unchecked_exec_requirements() {
    let tag1 = one_rule("tag1", ", tags=['supports-workers', 'no-cache']");
    let exec_info =
        get_filtered_execution_info(None, &tag1, /* allowTagsPropagation */ true).unwrap();
    assert_eq!(
        exec_info,
        map(&[("no-cache", ""), ("supports-workers", "")])
    );

    let exec_info = get_filtered_execution_info(
        Some(Value::new_none()),
        &tag1,
        /* allowTagsPropagation */ true,
    )
    .unwrap();
    assert_eq!(
        exec_info,
        map(&[("no-cache", ""), ("supports-workers", "")])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/TargetUtilsTest.java:340 TargetUtilsTest.testFilteredExecutionInfo_whenIncompatibleFlagDisabled
#[test]
#[ignore = "needs TargetUtils.getFilteredExecutionInfo public (pub(crate) in blaze_analysis starlark/util.rs:303; sent to root)"]
fn test_filtered_execution_info_when_incompatible_flag_disabled() {
    // when --incompatible_allow_tags_propagation=false
    let tag1 = one_rule("tag1", ", tags=['supports-workers', 'no-cache']");
    Module::with_temp_heap(|module| {
        let heap = module.heap();
        let execution_requirements_unchecked = dict(heap, &[("no-remote", "1")]);
        let exec_info = get_filtered_execution_info(
            Some(execution_requirements_unchecked),
            &tag1,
            /* allowTagsPropagation */ false,
        )
        .unwrap();
        assert_eq!(exec_info, map(&[("no-remote", "1")]));
    });
}

/// `(Rule) getTarget(label)`.
fn get_rule(t: &mut BuildViewTestCase, label: &str) -> Arc<Rule> {
    get_target(t, label)
        .as_rule()
        .unwrap_or_else(|| panic!("ClassCastException: {label} is not a Rule"))
        .clone()
}

// Java: src/test/java/com/google/devtools/build/lib/packages/TargetUtilsTest.java:358 TargetUtilsTest.testExecutionInfoMisc
#[test]
fn test_execution_info_misc() {
    // Migrated from a removed test class that was focused on top-level build configuration.
    // TODO(anyone): remove tests here that are redundant w.r.t. the other tests in this file.
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "x/BUILD",
        &[r#"load("//test_defs:foo_binary.bzl", "foo_binary")
load("//test_defs:foo_test.bzl", "foo_test")

foo_test(
    name = "y",
    size = "small",
    srcs = ["a"],
    tags = [
        "exclusive",
        "local",
        "manual",
    ],
)

foo_test(
    name = "z",
    size = "small",
    srcs = ["a"],
    tags = [
        "othertag",
        "requires-feature2",
    ],
)

foo_test(
    name = "k",
    size = "small",
    srcs = ["a"],
    tags = ["requires-feature1"],
)

foo_test(
    name = "exclusive_if_local",
    size = "small",
    srcs = ["a"],
    tags = ["exclusive-if-local"],
)

foo_test(
    name = "exclusive_only",
    size = "small",
    srcs = ["a"],
    tags = ["exclusive"],
)

test_suite(
    name = "ts",
    tests = ["z"],
)

foo_binary(
    name = "x",
    srcs = [
        "a",
        "b",
        "c",
    ],
)

genrule(
    name = "gen1",
    srcs = [],
    outs = [
        "t1",
        "t2",
    ],
    cmd = "my cmd",
)

genrule(
    name = "gen2",
    srcs = ["liba.so"],
    outs = ["libnewa.so"],
    cmd = "my cmd",
)
"#],
    );
    let x = get_target(&mut t, "//x:x");
    assert!(!is_test_rule(&x));
    let ts = get_target(&mut t, "//x:ts");
    assert!(!is_test_rule(&ts));
    assert!(is_test_or_test_suite_rule(&ts));
    let z_target = get_target(&mut t, "//x:z");
    let z = get_rule(&mut t, "//x:z");
    assert!(is_test_rule(&z_target));
    assert!(is_test_or_test_suite_rule(&z_target));
    assert!(!is_exclusive_test_rule(&z));
    assert!(!is_exclusive_if_local_test_rule(&z));
    assert!(!is_local_test_rule(&z));
    assert!(!has_manual_tag(&z_target));
    assert!(!get_execution_info(&z).contains_key("requires-feature1"));
    assert!(get_execution_info(&z).contains_key("requires-feature2"));
    let k_target = get_target(&mut t, "//x:k");
    let k = get_rule(&mut t, "//x:k");
    assert!(is_test_rule(&k_target));
    assert!(is_test_or_test_suite_rule(&k_target));
    assert!(!is_exclusive_test_rule(&k));
    assert!(!is_exclusive_if_local_test_rule(&k));
    assert!(!is_local_test_rule(&k));
    assert!(!has_manual_tag(&k_target));
    assert!(get_execution_info(&k).contains_key("requires-feature1"));
    assert!(!get_execution_info(&k).contains_key("requires-feature2"));
    let y_target = get_target(&mut t, "//x:y");
    let y = get_rule(&mut t, "//x:y");
    assert!(is_test_rule(&y_target));
    assert!(is_test_or_test_suite_rule(&y_target));
    assert!(is_exclusive_test_rule(&y));
    assert!(!is_exclusive_if_local_test_rule(&y));
    assert!(is_local_test_rule(&y));
    assert!(has_manual_tag(&y_target));
    assert!(!get_execution_info(&y).contains_key("requires-feature1"));
    assert!(!get_execution_info(&y).contains_key("requires-feature2"));
    let exclusive_if_run_locally = get_rule(&mut t, "//x:exclusive_if_local");
    assert!(is_exclusive_if_local_test_rule(&exclusive_if_run_locally));
    assert!(!is_local_test_rule(&exclusive_if_run_locally));
    assert!(!is_exclusive_test_rule(&exclusive_if_run_locally));
    let exclusive = get_rule(&mut t, "//x:exclusive_only");
    assert!(is_exclusive_test_rule(&exclusive));
    assert!(!is_local_test_rule(&exclusive)); // LOCAL tag gets added later.
    assert!(!is_exclusive_if_local_test_rule(&exclusive));
}
