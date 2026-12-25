//! The rest of `StarlarkRuleClassFunctionsTest` is in `starlark_rule_class_functions_analysis_test.rs`
//! (this crate), `blaze_packages/src/starlark_defs/tests.rs` and
//! `blaze_sky_loading/src/tests/starlark_rule_class_functions_test.rs`.
//!
//! Port of the cases of `src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java` that need a configured target
//! (`createRuleContext`, `getConfiguredTarget`, `update`), on [`BuildViewTestCase`].
//!
//! How the Java test environment maps onto the harness:
//! - `createRuleContext(label)` is `new StarlarkRuleContext(getRuleContextForStarlark(
//!   getConfiguredTarget(label)), null)`. Its `getRuleClassUnderEvaluation()` is the rule's own
//!   class until `ctx.super()` runs (StarlarkRuleContext's constructor), so it is read here from
//!   the harness's rule context (`get_rule_context(..).get_rule().get_rule_class_object()`), and
//!   `context.getAttr().getValue(name)` is `ruleContext.attr.<name>` evaluated against the rule
//!   context (`with_rule_context_eval`).
//! - `assertThrows(AssertionError.class, () -> createRuleContext(...))` is the panic of the
//!   harness's fail-fast handler (its message is the first error event, as Java's).

use std::sync::Arc;

use blaze_actions::analysis::starlark::starlark_file::artifact_from_value;
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_analysis::configuredtargets::target_value::StarlarkTarget;
use blaze_cmdline::Label;
use blaze_events::EventKind;
use blaze_packages::rule_class::ProviderKey;
use blaze_packages::rule_class::rule_class::{RuleClass, RuleClassType};
use blaze_starlark::structs::StarlarkInfo;
use starlark::values::Value;
use starlark::values::dict::DictRef;
use starlark::values::list::ListRef;

use crate::testing::analysis_mock::CONSTRAINTS_PACKAGE_ROOT;
use crate::testing::{BuildViewTestCase, get_files_to_build};

/// The `@Before` method `createBuildFile`.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:159 StarlarkRuleClassFunctionsTest.createBuildFile
fn set_up() -> BuildViewTestCase {
    let t = BuildViewTestCase::new();
    t.scratch.file(
        "foo/BUILD",
        &[r#"load("@rules_java//java:defs.bzl", "java_library")
genrule(
    name = "foo",
    srcs = [
        "a.txt",
        "b.img",
    ],
    outs = ["c.txt"],
    cmd = "dummy_cmd",
    tools = ["t.exe"],
)

genrule(
    name = "bar",
    srcs = [
        ":jl",
        ":gl",
    ],
    outs = ["d.txt"],
    cmd = "dummy_cmd",
)

java_library(
    name = "jl",
    srcs = ["a.java"],
)

genrule(
    name = "gl",
    srcs = ["a.go"],
    outs = [
        "gl.a",
        "gl.gcgox",
    ],
    cmd = "touch $(OUTS)",
    output_to_bindir = 1,
)
"#],
    );
    t
}

/// `createRuleContext(label).getRuleClassUnderEvaluation()` (see the module documentation).
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:134 StarlarkRuleClassFunctionsTest.createRuleContext
fn rule_class_under_evaluation(t: &mut BuildViewTestCase, label: &str) -> Arc<RuleClass> {
    let target = t
        .get_configured_target(label)
        .expect("the configured target");
    t.get_rule_context(&target)
        .get_rule()
        .get_rule_class_object()
        .to_arc()
}

/// `createRuleContext(label).getRuleContext().getRule().getRuleClassObject()
/// .getRuleDefinitionEnvironmentDigest()`.
fn rule_definition_environment_digest(t: &mut BuildViewTestCase, label: &str) -> Vec<u8> {
    rule_class_under_evaluation(t, label)
        .get_rule_definition_environment_digest()
        .expect("a Starlark rule class has a digest")
        .to_vec()
}

/// `assertThrows(AssertionError.class, () -> createRuleContext(label))`: the fail-fast handler's
/// message.
fn assert_fail_fast(t: &mut BuildViewTestCase, label: &str) -> String {
    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        t.get_configured_target(label);
    }))
    .expect_err("expected an AssertionError (an error event with the fail-fast handler)");
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default()
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:1556 StarlarkRuleClassFunctionsTest.testRuleImplementation
#[test]
fn test_rule_implementation() {
    let mut t = set_up();
    // evalAndExport(ev, "def impl(ctx): return None", "rule1 = rule(impl)"), then
    // ((StarlarkRuleFunction) ev.lookup("rule1")).getRuleClass().
    // PORT: the harness has no `BazelEvaluationTestCase`; the lines are a .bzl file loaded by a
    // package, and the exported rule's class is read from a target of that rule (the same
    // RuleClass object).
    t.scratch.file(
        "ev_test/label.bzl",
        &["def impl(ctx): return None", "rule1 = rule(impl)"],
    );
    t.scratch.file(
        "ev_test/BUILD",
        &["load(':label.bzl', 'rule1')", "rule1(name = 'ev_rule1')"],
    );
    let target = t
        .get_target("//ev_test:ev_rule1")
        .unwrap_or_else(|e| panic!("{e:?}"));
    let c = target
        .as_rule()
        .expect("a rule")
        .get_rule_class_object()
        .clone();
    assert_eq!(
        c.get_configured_target_function()
            .expect("a Starlark rule class has an implementation")
            .get_name(),
        "impl"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:1588 StarlarkRuleClassFunctionsTest.testStarlarkLabelAndName
#[test]
fn test_starlark_label_and_name() {
    let mut t = set_up();
    t.scratch.file(
        "p/rule_meta_constructor.bzl",
        &["def rule_meta_constructor(impl):", "    return rule(impl)"],
    );
    t.scratch.file(
        "p/rule_definition.bzl",
        &[
            "load(\"rule_meta_constructor.bzl\", \"rule_meta_constructor\")",
            "",
            "def _impl(ctx):",
            "    pass",
            "",
            "original_rule_symbol = rule_meta_constructor(_impl)",
        ],
    );
    t.scratch.file(
        "p/rule_alias.bzl",
        &[
            "load(\"rule_definition.bzl\", \"original_rule_symbol\")",
            "",
            "aliased_rule_symbol = original_rule_symbol",
        ],
    );
    t.scratch.file(
        "p/BUILD",
        &[
            "load(\"rule_alias.bzl\", \"aliased_rule_symbol\")",
            "",
            "aliased_rule_symbol(name = \"p\")",
        ],
    );

    let rule_class = rule_class_under_evaluation(&mut t, "//p");
    assert_eq!(
        rule_class.get_rule_definition_environment_label(),
        Some(&Label::parse_canonical_unchecked("//p:rule_definition.bzl"))
    );
    assert_eq!(
        rule_class.get_starlark_extension_label(),
        Some(&Label::parse_canonical_unchecked("//p:rule_definition.bzl"))
    );
    assert_eq!(rule_class.get_name(), "original_rule_symbol");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:1867 StarlarkRuleClassFunctionsTest.testIntAttributeValueMustBeInt32
#[test]
fn test_int_attribute_value_must_be_int32() {
    let mut t = set_up();
    // This is a test of the loading phase. Move somewhere more appropriate.
    t.scratch.file(
        "p/inc.bzl",
        &[
            "def _impl(ctx):",
            "    pass",
            "",
            "r = rule(_impl, attrs = dict(i = attr.int()))",
        ],
    );
    t.scratch.file(
        "p/BUILD",
        &[
            "load(\"inc.bzl\", \"r\")",
            "",
            "r(",
            "    name = \"p\",",
            "    i = 0x10000 * 0x10000,",
            ")",
        ],
    );
    let expected = assert_fail_fast(&mut t, "//p");
    assert!(
        expected.contains(
            "for attribute 'i' of 'r', got 4294967296, want value in signed 32-bit range"
        ),
        "{expected}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:1894 StarlarkRuleClassFunctionsTest.testIntegerConcatTruncates
#[test]
fn test_integer_concat_truncates() {
    let mut t = set_up();
    // The Type.INTEGER.concat operator, as used to resolve select(int)+select(int)
    // after rule construction, has a range of int32.
    t.scratch.file(
        "p/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_test.bzl\", \"cc_test\")",
            "# -0x7fffffff + -0x7fffffff = 2",
            "s = select({\"//conditions:default\": -0x7fffffff})",
            "",
            "cc_test(",
            "    name = \"c\",",
            "    shard_count = s + s,",
            ")",
        ],
    );
    let shard_count = t.with_rule_context_eval("//p:c", |ev| {
        ev.eval(&["ruleContext.attr.shard_count"])
            .unwrap_or_else(|e| panic!("{e}"))
            .unpack_i32()
    });
    assert_eq!(shard_count, Some(2));
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:2141 StarlarkRuleClassFunctionsTest.testJsonFileEncoding
#[test]
fn test_json_file_encoding() {
    let mut t = set_up();
    // Test that File objects can be encoded as JSON
    t.scratch.file(
        "test/BUILD",
        &[
            "load(\"//test:rule.bzl\", \"test_rule\")",
            "test_rule(",
            "    name = \"test\",",
            "    src = \"test.txt\",",
            ")",
        ],
    );

    t.scratch.file(
        "test/rule.bzl",
        &[r#"def _impl(ctx):
    input = {"file": ctx.file.src, "other": True}
    expected_output = {
        "file": {
            "path": ctx.file.src.path,
            "short_path": ctx.file.src.short_path,
            "root": ctx.file.src.root.path,
        },
        "other": True
    }
    encoded = json.encode(input)
    decoded = json.decode(encoded)

    if decoded != expected_output:
        fail("JSON encode/decode of File did not round-trip. Expected: {}, actual: {}".format(expected_output, decoded))

    return []

test_rule = rule(
    implementation = _impl,
    attrs = {"src": attr.label(allow_single_file=True, mandatory=True)}
)
"#],
    );

    t.scratch.file("test/test.txt", &["test content"]);

    let _unused = rule_class_under_evaluation(&mut t, "//test:test");
    // The rule implementation tests the JSON encoding internally
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:3171 StarlarkRuleClassFunctionsTest.testMandatoryConfigParameterForExecutableLabels
#[test]
fn test_mandatory_config_parameter_for_executable_labels() {
    let mut t = set_up();
    t.scratch.file(
        "third_party/foo/extension.bzl",
        &[
            "def _main_rule_impl(ctx):",
            "    pass",
            "",
            "my_rule = rule(",
            "    _main_rule_impl,",
            "    attrs = {",
            "        \"exe\": attr.label(executable = True, allow_files = True),",
            "    },",
            ")",
        ],
    );
    t.scratch.file(
        "third_party/foo/BUILD",
        &[
            "load(\":extension.bzl\", \"my_rule\")",
            "",
            "my_rule(",
            "    name = \"main\",",
            "    exe = \":tool.sh\",",
            ")",
        ],
    );

    let expected = assert_fail_fast(&mut t, "//third_party/foo:main");
    assert!(
        expected.contains("cfg parameter is mandatory when executable=True is provided."),
        "{expected}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:3388 StarlarkRuleClassFunctionsTest.testRuleFunctionReturnsNone
#[test]
fn test_rule_function_returns_none() {
    let mut t = set_up();
    t.scratch.file(
        "test/rule.bzl",
        &[
            "def _impl(ctx):",
            "    pass",
            "",
            "foo_rule = rule(",
            "    implementation = _impl,",
            "    attrs = {\"params\": attr.string_list()},",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load(\":rule.bzl\", \"foo_rule\")",
            "",
            "# Custom rule should return None",
            "r = foo_rule(name = \"foo\")",
            "",
            "# Native rule should return None",
            "c = filegroup(name = \"cc\")",
            "",
            "foo_rule(",
            "    name = \"check\",",
            "    params = [",
            "        type(r),",
            "        type(c),",
            "    ],",
            ")",
        ],
    );
    t.invalidate_packages();
    let params = t.with_rule_context_eval("//test:check", |ev| {
        let v = ev
            .eval(&["ruleContext.attr.params"])
            .unwrap_or_else(|e| panic!("{e}"));
        starlark::values::list::ListRef::from_value(v)
            .expect("ClassCastException: StarlarkList")
            .iter()
            .map(|e| e.unpack_str().expect("a string").to_string())
            .collect::<Vec<_>>()
    });
    assert_eq!(params[0], "NoneType");
    assert_eq!(params[1], "NoneType");
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:3463 StarlarkRuleClassFunctionsTest.ruleDefinitionEnvironmentDigest_unaffectedByTargetAttrValueChange
#[test]
fn rule_definition_environment_digest_unaffected_by_target_attr_value_change() {
    let mut t = set_up();
    t.scratch.file(
        "r/def.bzl",
        &[
            "Info = provider()",
            "def _r(ctx):",
            "    return Info(value = ctx.attr.text)",
            "",
            "r = rule(implementation = _r, attrs = {\"text\": attr.string()})",
        ],
    );
    t.scratch.file(
        "r/BUILD",
        &[
            "load(\":def.bzl\", \"r\")",
            "",
            "r(",
            "    name = \"r\",",
            "    text = \"old\",",
            ")",
        ],
    );
    let old_digest = rule_definition_environment_digest(&mut t, "//r:r");

    t.scratch.delete_file("r/BUILD");
    t.scratch.file(
        "r/BUILD",
        &[
            "load(\":def.bzl\", \"r\")",
            "",
            "r(",
            "    name = \"r\",",
            "    text = \"new\",",
            ")",
        ],
    );
    // Signal SkyFrame to discover changed files.
    t.handle_diffs_for_testing();
    let new_digest = rule_definition_environment_digest(&mut t, "//r:r");

    assert_eq!(new_digest, old_digest);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:3514 StarlarkRuleClassFunctionsTest.ruleDefinitionEnvironmentDigest_accountsForFunctionWhenCreatingRuleWithAMacro
#[test]
fn rule_definition_environment_digest_accounts_for_function_when_creating_rule_with_a_macro() {
    let mut t = set_up();
    t.scratch.file(
        "r/create.bzl",
        &["def create(impl): return rule(implementation=impl)"],
    );
    t.scratch.file(
        "r/def.bzl",
        &[
            "load(\":create.bzl\", \"create\")",
            "Info = provider()",
            "def f(ctx):",
            "    return Info(value = \"OLD\")",
            "",
            "r = create(f)",
        ],
    );
    t.scratch.file(
        "r/BUILD",
        &["load(\":def.bzl\", \"r\")", "", "r(name = \"r\")"],
    );
    let old_digest = rule_definition_environment_digest(&mut t, "//r:r");

    t.scratch.delete_file("r/def.bzl");
    t.scratch.file(
        "r/def.bzl",
        &[
            "load(\":create.bzl\", \"create\")",
            "Info = provider()",
            "def f(ctx):",
            "    return Info(value = \"NEW\")",
            "",
            "r = create(f)",
        ],
    );
    // Signal SkyFrame to discover changed files.
    t.handle_diffs_for_testing();
    let new_digest = rule_definition_environment_digest(&mut t, "//r:r");

    assert_ne!(new_digest, old_digest);
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:3565 StarlarkRuleClassFunctionsTest.ruleDefinitionEnvironmentDigest_accountsForAttrsWhenCreatingRuleWithMacro
#[test]
fn rule_definition_environment_digest_accounts_for_attrs_when_creating_rule_with_macro() {
    let mut t = set_up();
    t.scratch.file(
        "r/create.bzl",
        &[
            "Info = provider()",
            "def f(ctx):",
            "    return Info(value = json.encode(ctx.attr))",
            "",
            "def create(attrs):",
            "    return rule(implementation = f, attrs = attrs)",
        ],
    );
    t.scratch.file(
        "r/def.bzl",
        &["load(\":create.bzl\", \"create\")", "", "r = create({})"],
    );
    t.scratch.file(
        "r/BUILD",
        &["load(\":def.bzl\", \"r\")", "", "r(name = \"r\")"],
    );
    let old_digest = rule_definition_environment_digest(&mut t, "//r:r");

    t.scratch.delete_file("r/def.bzl");
    t.scratch.file(
        "r/def.bzl",
        &[
            "load(\":create.bzl\", \"create\")",
            "",
            "r = create({\"value\": attr.string(default = \"\")})",
        ],
    );
    // Signal SkyFrame to discover changed files.
    t.handle_diffs_for_testing();
    let new_digest = rule_definition_environment_digest(&mut t, "//r:r");

    assert_ne!(new_digest, old_digest);
}

// -------------------------------------------------------------------------------------------
// Helpers of the cases below.

/// `TestConstants.JAVA_TOOLCHAIN_TYPE`.
// Java: src/test/java/com/google/devtools/build/lib/testutil/TestConstants.java:182 TestConstants.JAVA_TOOLCHAIN_TYPE
const JAVA_TOOLCHAIN_TYPE: &str = "@@bazel_tools//tools/jdk:toolchain_type";
/// `TestConstants.CPP_TOOLCHAIN_TYPE`.
// Java: src/test/java/com/google/devtools/build/lib/testutil/TestConstants.java:185 TestConstants.CPP_TOOLCHAIN_TYPE
const CPP_TOOLCHAIN_TYPE: &str = "@@bazel_tools//tools/cpp:toolchain_type";

/// `(StructImpl) target.get(new StarlarkProvider.Key(keyForBuild(Label.parseCanonical(bzl)),
/// symbol))`, passed to `f` as a `StarlarkInfo`.
fn with_provider<R>(
    target: &ConfiguredTarget,
    bzl: &str,
    symbol: &str,
    f: impl FnOnce(&StarlarkInfo) -> R,
) -> R {
    let info = BuildViewTestCase::get_starlark_provider(target, bzl, symbol)
        .unwrap_or_else(|| panic!("NullPointerException: no {symbol} provider"));
    let info = StarlarkInfo::from_value(info.value()).expect("ClassCastException: StructImpl");
    f(info)
}

/// `info.getValue(name)`.
fn get_value<'v>(info: &StarlarkInfo<'v>, name: &str) -> Value<'v> {
    info.get_field(name)
        .unwrap_or_else(|| panic!("no field {name}"))
}

/// The `ConfiguredTarget` a Starlark target value wraps.
fn configured_target(v: Value) -> ConfiguredTarget {
    StarlarkTarget::configured_target_of(v)
        .unwrap_or_else(|| panic!("ClassCastException: {v} is not a ConfiguredTarget"))
        .clone()
}

/// The entries of a Starlark dict, in order.
fn dict_entries(v: Value) -> Vec<(Value, Value)> {
    DictRef::from_value(v)
        .expect("ClassCastException: Map")
        .iter()
        .collect()
}

/// The string keys of a Starlark dict, in order.
fn dict_string_keys(v: Value) -> Vec<String> {
    dict_entries(v)
        .into_iter()
        .map(|(k, _)| k.unpack_str().expect("a String key").to_string())
        .collect()
}

/// `((Map<String, ?>) v).get(key)`.
fn dict_get<'v>(v: Value<'v>, key: &str) -> Value<'v> {
    dict_entries(v)
        .into_iter()
        .find(|(k, _)| k.unpack_str() == Some(key))
        .map(|(_, v)| v)
        .unwrap_or_else(|| panic!("no key {key}"))
}

/// The elements of a Starlark sequence.
fn list_items(v: Value) -> Vec<Value> {
    ListRef::from_value(v)
        .expect("ClassCastException: Sequence")
        .iter()
        .collect()
}

/// `getFilesToBuild(target).getSingleton().getExecPathString()`.
fn single_file_to_build(target: &ConfiguredTarget) -> String {
    let files = get_files_to_build(target).to_list();
    assert_eq!(files.len(), 1, "getSingleton: {files:?}");
    files[0].get_exec_path_string().to_string()
}

/// Truth `containsExactly` of strings, any order.
fn assert_contains_exactly(actual: Vec<String>, expected: &[&str]) {
    let mut actual = actual;
    actual.sort();
    let mut expected: Vec<String> = expected.iter().map(|s| s.to_string()).collect();
    expected.sort();
    assert_eq!(actual, expected);
}

/// `comparingElementsUsing(endsWith).containsExactly(expected...)`: each actual string ends with
/// a distinct expected suffix.
fn assert_contains_exactly_ends_with(actual: Vec<String>, expected: &[&str]) {
    assert_eq!(actual.len(), expected.len(), "{actual:?} vs {expected:?}");
    let mut unmatched: Vec<&str> = expected.to_vec();
    for a in &actual {
        let i = unmatched
            .iter()
            .position(|e| a.ends_with(e))
            .unwrap_or_else(|| panic!("{a} ends with none of {unmatched:?}"));
        unmatched.remove(i);
    }
}

/// `scratchParentRule(rule, ruleArgs...)`.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:4956 StarlarkRuleClassFunctionsTest.scratchParentRule
fn scratch_parent_rule(t: &BuildViewTestCase, rule: &str, rule_args: &[&str]) {
    t.scratch.file("extend_rule_testing/parent/BUILD", &[]);
    let mut lines: Vec<String> = vec![
        "ParentInfo = provider()".to_string(),
        "def _impl(ctx):".to_string(),
        "  return [ParentInfo()]".to_string(),
        format!("{rule} = rule("),
        "  implementation = _impl,".to_string(),
        "  extendable = True,".to_string(),
        "  attrs = { ".to_string(),
        "    'srcs': attr.label_list(allow_files = ['.parent']),".to_string(),
        "    'deps': attr.label_list(providers = [ParentInfo]),".to_string(),
        "  },".to_string(),
    ];
    lines.extend(rule_args.iter().map(|s| s.to_string()));
    lines.push(")".to_string());
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    t.scratch
        .file("extend_rule_testing/parent/parent.bzl", &lines);
}

/// `getRuleContext(getConfiguredTarget(label)).getRule().getRuleClassObject()`.
fn rule_class_of(t: &mut BuildViewTestCase, target: &ConfiguredTarget) -> Arc<RuleClass> {
    t.get_rule_context(target)
        .get_rule()
        .get_rule_class_object()
        .to_arc()
}

/// Java `new BazelEvaluationTestCase("//extend_rule_testing:child.bzl")`.
///
/// PORT: the harness has no `BazelEvaluationTestCase`. As the `Ev` of `starlark_subrule_test.rs`,
/// the statements executed so far are the .bzl file `//extend_rule_testing:child.bzl`, which
/// `//extend_rule_testing:BUILD` loads; `checkEvalError(msg, lines)` is an ERROR event of loading
/// that package. Two differences follow from one file standing for a sequence of programs on one
/// module: a statement that assigns a global already assigned replaces the earlier statement (a
/// .bzl file cannot assign a global twice; Java's later program rebinds it), and the event
/// carries the error as `Error in rule: <msg>`, so the message is checked as contained (Java
/// checks the exception message for equality). `ev.update("config", new StarlarkConfig())` binds
/// what a .bzl file has predeclared already.
struct ChildBzlEv {
    /// The statements executed so far (each a list of lines), with the global each assigns.
    statements: Vec<(Option<String>, Vec<String>)>,
}

impl ChildBzlEv {
    fn new() -> ChildBzlEv {
        ChildBzlEv {
            statements: Vec::new(),
        }
    }

    fn assigned_global(lines: &[&str]) -> Option<String> {
        let first = lines.first()?;
        let (name, _) = first.split_once(" = ")?;
        let name = name.trim();
        (!name.is_empty() && name.chars().all(|c| c == '_' || c.is_ascii_alphanumeric()))
            .then(|| name.to_string())
    }

    fn with_statement(&self, lines: &[&str]) -> Vec<(Option<String>, Vec<String>)> {
        let global = Self::assigned_global(lines);
        let mut statements: Vec<_> = self
            .statements
            .iter()
            .filter(|(g, _)| global.is_none() || g != &global)
            .cloned()
            .collect();
        statements.push((global, lines.iter().map(|l| l.to_string()).collect()));
        statements
    }

    fn write(t: &mut BuildViewTestCase, statements: &[(Option<String>, Vec<String>)]) {
        let mut file: Vec<String> = statements
            .iter()
            .flat_map(|(_, lines)| lines.iter().cloned())
            .collect();
        file.push("ev_loaded = True".to_string());
        let file: Vec<&str> = file.iter().map(String::as_str).collect();
        t.scratch
            .overwrite_file("extend_rule_testing/child.bzl", &file);
        t.scratch.overwrite_file(
            "extend_rule_testing/BUILD",
            &[
                "load(':child.bzl', 'ev_loaded')",
                "filegroup(name = 'ev_loaded_target')",
            ],
        );
        // The stand-in rewrites its files in place (Java's evaluation test case has no graph):
        // the next load must see them.
        let root = blaze_vfs::Root::from_path(t.root_directory.clone());
        t.invalidate_files_under_path_for_testing(
            blaze_vfs::ModifiedFileSet::builder()
                .modify(blaze_vfs::PathFragment::create(
                    "extend_rule_testing/child.bzl",
                ))
                .modify(blaze_vfs::PathFragment::create("extend_rule_testing/BUILD"))
                .build(),
            &root,
        );
    }

    /// `ev.exec(lines...)` / `ev.execAndExport(lines...)`: the lines execute without error.
    fn exec(&mut self, t: &mut BuildViewTestCase, lines: &[&str]) {
        let statements = self.with_statement(lines);
        Self::write(t, &statements);
        t.get_target("//extend_rule_testing:ev_loaded_target")
            .unwrap_or_else(|e| panic!("{e:?}"));
        self.statements = statements;
    }

    /// `ev.checkEvalError(msg, lines...)`.
    fn check_eval_error(&self, t: &mut BuildViewTestCase, msg: &str, lines: &[&str]) {
        let mut statement: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
        // An expression statement of the Java test; assigned so that the .bzl file runs it.
        statement[0] = format!("ev_value = {}", statement[0]);
        let statement: Vec<&str> = statement.iter().map(String::as_str).collect();
        let statements = self.with_statement(&statement);
        Self::write(t, &statements);
        t.remove_fail_fast_handler();
        assert!(
            t.get_target("//extend_rule_testing:ev_loaded_target")
                .is_err(),
            "Expected error '{msg}' but got no error"
        );
        t.assert_contains_event_of_kinds(msg, EventKind::ERRORS);
    }
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:3654 StarlarkRuleClassFunctionsTest.testAttrWithAspectRequiringAspects_requiredNativeAspect_getsParamsFromBaseRules
#[test]
fn test_attr_with_aspect_requiring_aspects_required_native_aspect_gets_params_from_base_rules() {
    let mut t = set_up_with_parametrized_native_aspect();
    t.scratch.file(
        "lib.bzl",
        &[r#"rule_prov = provider()

def _impl(target, ctx):
    pass

aspect_a = aspect(
    implementation = _impl,
    requires = [parametrized_native_aspect],
    attr_aspects = ["deps"],
    required_providers = [rule_prov],
)

def impl(ctx):
    return None

my_rule = rule(
    impl,
    attrs = {
        "deps": attr.label_list(aspects = [aspect_a]),
        "aspect_attr": attr.string(),
    },
)
"#],
    );
    t.scratch.file(
        "BUILD",
        &[
            "load(':lib.bzl', 'my_rule')",
            "my_rule(name = 'main', aspect_attr = 'v1')",
        ],
    );

    let target = t
        .get_configured_target("//:main")
        .expect("the configured target");
    let rule_context = t.get_rule_context(&target);

    let rule = rule_context.get_rule();
    let attr = rule
        .get_rule_class_object()
        .get_attribute_provider()
        .get_attribute_by_name("deps");
    let aspects = attr.get_aspects(rule);
    let required_native_aspect = &aspects[0];
    assert_eq!(
        required_native_aspect.get_aspect_class().get_name(),
        "ParametrizedAspectWithProvider"
    );
    assert_eq!(
        required_native_aspect
            .get_definition()
            .get_attributes()
            .get("aspect_attr")
            .expect("aspect_attr")
            .get_default_value_unchecked()
            .and_then(|v| v.as_str()),
        Some("v1")
    );
}

/// The test's `createRuleClassProvider`: `TestRuleClassProvider.addStandardRules`, the bzl
/// toplevel `parametrized_native_aspect` and the native aspect class
/// `PARAMETRIZED_STARLARK_NATIVE_ASPECT_WITH_PROVIDER`, plus the `createBuildFile` files.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:146 StarlarkRuleClassFunctionsTest.createRuleClassProvider
fn set_up_with_parametrized_native_aspect() -> BuildViewTestCase {
    use crate::testing::test_aspects::PARAMETRIZED_STARLARK_NATIVE_ASPECT_WITH_PROVIDER;
    use crate::testing::test_rule_class_provider::{
        ConfiguredRuleClassProviderBuilder, TestRuleClassProvider,
    };
    let mut builder = ConfiguredRuleClassProviderBuilder::new();
    TestRuleClassProvider::add_standard_rules(&mut builder);
    builder.add_bzl_toplevel("parametrized_native_aspect", starlark_native_aspect_entry());
    builder.add_native_aspect_class(PARAMETRIZED_STARLARK_NATIVE_ASPECT_WITH_PROVIDER.clone());
    let mut t = set_up();
    t.use_rule_class_provider(builder.build());
    t
}

/// `TestAspects.PARAMETRIZED_STARLARK_NATIVE_ASPECT_WITH_PROVIDER` as a Starlark value (a
/// `StarlarkNativeAspect`).
fn starlark_native_aspect_entry() -> blaze_packages::builtins::EnvEntry {
    use crate::testing::test_aspects::PARAMETRIZED_STARLARK_NATIVE_ASPECT_WITH_PROVIDER;
    blaze_packages::starlark_defs::aspect::StarlarkNativeAspect::env_entry(
        PARAMETRIZED_STARLARK_NATIVE_ASPECT_WITH_PROVIDER.clone(),
    )
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:3703 StarlarkRuleClassFunctionsTest.initializer_allowlist
#[test]
fn initializer_allowlist() {
    let mut t = set_up();
    t.scratch.file(
        "p/b.bzl",
        &[
            "def initializer(**kwargs):",
            "    return kwargs",
            "",
            "def impl(ctx):",
            "    pass",
            "",
            "my_rule = rule(impl, initializer = initializer)",
        ],
    );
    t.scratch.file(
        "p/BUILD",
        &[
            "load(\":b.bzl\", \"my_rule\")",
            "",
            "my_rule(name = \"my_target\")",
        ],
    );
    t.set_build_language_options(&["--noexperimental_rule_extension_api"]);

    // reporter.removeHandler(failFastHandler); reporter.addHandler(ev.getEventCollector())
    t.remove_fail_fast_handler();
    t.get_configured_target("//p:my_target");

    t.assert_contains_event_of_kinds(
        "Non-allowlisted attempt to use initializer.",
        EventKind::ERRORS,
    );
}

/// The `a/BUILD` and `a/a.bzl` of the split-configuration dict cases.
fn write_split_dict_rule(t: &BuildViewTestCase, build_dict: &str, attr: &str) {
    t.scratch.file(
        "a/BUILD",
        &[
            "load(\":a.bzl\", \"a\")",
            &format!("a(name=\"a\", dict={build_dict})"),
            "",
            "filegroup(name=\"foo\", srcs=[\"foo.txt\"])",
            "genrule(name=\"gen\", srcs=[], outs=[\"gen.txt\"], cmd=\"exit 1\")",
        ],
    );
    t.scratch.file(
        "a/a.bzl",
        &[
            "DictInfo = provider(fields=[\"dict\"])",
            "",
            "def _a_impl(ctx):",
            "    return [DictInfo(dict = ctx.split_attr.dict)]",
            "",
            "def _trans_impl(settings, attr):",
            "  return {",
            "    \"fastbuild_key\": {\"//command_line_option:compilation_mode\": \"fastbuild\"},",
            "    \"dbg_key\": {\"//command_line_option:compilation_mode\": \"dbg\"},",
            "  }",
            "",
            "trans = transition(",
            "    implementation = _trans_impl,",
            "    inputs = [],",
            "    outputs = [\"//command_line_option:compilation_mode\"])",
            "",
            "a = rule(",
            "    implementation=_a_impl,",
            &format!("    attrs={{\"dict\": attr.{attr}(cfg=trans)}})"),
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:3898 StarlarkRuleClassFunctionsTest.stringKeyedLabelDictWithSplitConfiguration
#[test]
fn string_keyed_label_dict_with_split_configuration() {
    let mut t = set_up();
    write_split_dict_rule(
        &t,
        "{\"foo_key\": \":foo\", \"gen_key\": \":gen\"}",
        "string_keyed_label_dict",
    );

    let a = t
        .get_configured_target("//a:a")
        .expect("the configured target");
    with_provider(&a, "//a:a.bzl", "DictInfo", |info| {
        let dict = get_value(info, "dict");
        assert_contains_exactly(dict_string_keys(dict), &["fastbuild_key", "dbg_key"]);
        let fastbuild = dict_get(dict, "fastbuild_key");
        let dbg = dict_get(dict, "dbg_key");
        assert_contains_exactly(dict_string_keys(fastbuild), &["foo_key", "gen_key"]);
        assert_contains_exactly(dict_string_keys(dbg), &["foo_key", "gen_key"]);

        let file = |d: Value, k: &str| single_file_to_build(&configured_target(dict_get(d, k)));
        assert_eq!(file(fastbuild, "foo_key"), "a/foo.txt");
        assert_eq!(file(dbg, "foo_key"), "a/foo.txt");
        let gen_fastbuild = file(fastbuild, "gen_key");
        assert!(
            gen_fastbuild.ends_with("-fastbuild/bin/a/gen.txt"),
            "{gen_fastbuild}"
        );
        let gen_dbg = file(dbg, "gen_key");
        assert!(gen_dbg.ends_with("-dbg/bin/a/gen.txt"), "{gen_dbg}");
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:3995 StarlarkRuleClassFunctionsTest.initializer_labelKeyedStringDict
#[test]
fn initializer_label_keyed_string_dict() {
    let mut t = set_up();
    t.scratch.file("BUILD", &["filegroup(name = 'key')"]);
    t.scratch.file(
        "initializer_testing/b.bzl",
        &[r#"def initializer(**kwargs):
    return {}

MyInfo = provider()

def impl(ctx):
    return [MyInfo(dict = ctx.attr.dict)]

my_rule = rule(
    impl,
    initializer = initializer,
    attrs = {
        "dict": attr.label_keyed_string_dict(),
    },
)
"#],
    );
    t.scratch.file(
        "initializer_testing/BUILD",
        &[r#"load(":b.bzl", "my_rule")

my_rule(
    name = "my_target",
    dict = {"//:key": "val"},
)
"#],
    );

    let my_target = t
        .get_configured_target("//initializer_testing:my_target")
        .expect("the configured target");
    let key = t
        .get_configured_target("//:key")
        .expect("the configured target");
    with_provider(
        &my_target,
        "//initializer_testing:b.bzl",
        "MyInfo",
        |info| {
            let entries = dict_entries(get_value(info, "dict"));
            // keySet() containsExactly(key): the same configured target object.
            assert_eq!(entries.len(), 1);
            assert_eq!(configured_target(entries[0].0).identity(), key.identity());
            assert_eq!(entries[0].1.unpack_str(), Some("val"));
        },
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:4084 StarlarkRuleClassFunctionsTest.labelListDictWithSplitConfiguration
#[test]
fn label_list_dict_with_split_configuration() {
    let mut t = set_up();
    write_split_dict_rule(
        &t,
        "{\"foo_key\": [\":foo\", \":gen\"], \"gen_key\": [\":gen\"]}",
        "label_list_dict",
    );

    let a = t
        .get_configured_target("//a:a")
        .expect("the configured target");
    with_provider(&a, "//a:a.bzl", "DictInfo", |info| {
        let dict = get_value(info, "dict");
        assert_contains_exactly(dict_string_keys(dict), &["fastbuild_key", "dbg_key"]);
        let fastbuild = dict_get(dict, "fastbuild_key");
        let dbg = dict_get(dict, "dbg_key");
        assert_contains_exactly(dict_string_keys(fastbuild), &["foo_key", "gen_key"]);
        assert_contains_exactly(dict_string_keys(dbg), &["foo_key", "gen_key"]);

        let files = |d: Value, k: &str| -> Vec<String> {
            list_items(dict_get(d, k))
                .into_iter()
                .map(|target| single_file_to_build(&configured_target(target)))
                .collect()
        };
        assert_contains_exactly_ends_with(
            files(fastbuild, "foo_key"),
            &["a/foo.txt", "-fastbuild/bin/a/gen.txt"],
        );
        assert_contains_exactly_ends_with(
            files(dbg, "foo_key"),
            &["a/foo.txt", "-dbg/bin/a/gen.txt"],
        );
        assert_contains_exactly_ends_with(
            files(fastbuild, "gen_key"),
            &["-fastbuild/bin/a/gen.txt"],
        );
        assert_contains_exactly_ends_with(files(dbg, "gen_key"), &["-dbg/bin/a/gen.txt"]);
    });
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:4163 StarlarkRuleClassFunctionsTest.initializer_labelListDict
#[test]
fn initializer_label_list_dict() {
    let mut t = set_up();
    t.scratch.file(
        "BUILD",
        &["filegroup(name = 'val1')", "filegroup(name = 'val2')"],
    );
    t.scratch.file(
        "initializer_testing/b.bzl",
        &[r#"def initializer(**kwargs):
    return {}

MyInfo = provider()

def impl(ctx):
    return [MyInfo(dict = ctx.attr.dict)]

my_rule = rule(
    impl,
    initializer = initializer,
    attrs = {
        "dict": attr.label_list_dict(),
    },
)
"#],
    );
    t.scratch.file(
        "initializer_testing/BUILD",
        &[r#"load(":b.bzl", "my_rule")

my_rule(
    name = "my_target",
    dict = {"key1": ["//:val1", "//:val2"], "key2": ["//:val1"]},
)
"#],
    );

    let my_target = t
        .get_configured_target("//initializer_testing:my_target")
        .expect("the configured target");
    let val1 = t
        .get_configured_target("//:val1")
        .expect("the configured target");
    let val2 = t
        .get_configured_target("//:val2")
        .expect("the configured target");
    with_provider(
        &my_target,
        "//initializer_testing:b.bzl",
        "MyInfo",
        |info| {
            // containsExactly("key1", [val1, val2], "key2", [val1]).inOrder(): the same configured
            // target objects.
            let entries: Vec<(String, Vec<usize>)> = dict_entries(get_value(info, "dict"))
                .into_iter()
                .map(|(k, v)| {
                    (
                        k.unpack_str().expect("a String key").to_string(),
                        list_items(v)
                            .into_iter()
                            .map(|t| configured_target(t).identity())
                            .collect(),
                    )
                })
                .collect();
            assert_eq!(
                entries,
                vec![
                    ("key1".to_string(), vec![val1.identity(), val2.identity()]),
                    ("key2".to_string(), vec![val1.identity()]),
                ]
            );
        },
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:5125 StarlarkRuleClassFunctionsTest.extendRule_withInitializers
#[test]
fn extend_rule_with_initializers() {
    let mut t = set_up();
    t.scratch.file("extend_rule_testing/parent/BUILD", &[]);
    t.scratch.file(
        "extend_rule_testing/parent/parent.bzl",
        &[r#"ParentInfo = provider()

# only parents attributes
def _parent_initializer(name, srcs, deps):
    return {"deps": deps + ["//extend_rule_testing:parent_dep"]}

def _impl(ctx):
    return [ParentInfo()]

parent_library = rule(
    implementation = _impl,
    initializer = _parent_initializer,
    extendable = True,
    attrs = {
        "srcs": attr.label_list(allow_files = [".parent"]),
        "deps": attr.label_list(),
    },
)
"#],
    );
    t.scratch.file(
        "extend_rule_testing/child.bzl",
        &[
            r#"load("//extend_rule_testing/parent:parent.bzl", "parent_library")

ChildInfo = provider()

def _child_initializer(name, srcs, deps, runtime_deps = []):
    return {"deps": deps + [":child_dep"], "runtime_deps": runtime_deps + [":runtime_dep"]}

def _impl(ctx):
    return ctx.super() + [ChildInfo(
        srcs = ctx.files.srcs,
        deps = ctx.attr.deps,
        runtime_deps = ctx.attr.runtime_deps,
    )]

child_library = rule(
    implementation = _impl,
    initializer = _child_initializer,
    parent = parent_library,
    attrs = {
        "runtime_deps": attr.label_list(),
    },
)
"#,
        ],
    );
    t.scratch.file(
        "extend_rule_testing/BUILD",
        &[r#"load(":child.bzl", "child_library")

child_library(
    name = "my_target",
    srcs = ["a.parent"],
    deps = [":dep"],
)

filegroup(name = "dep")

filegroup(name = "child_dep")

filegroup(name = "parent_dep")

filegroup(name = "runtime_dep")
"#],
    );

    let my_target = t
        .get_configured_target("//extend_rule_testing:my_target")
        .expect("the configured target");
    let rule_class = rule_class_of(&mut t, &my_target);

    t.assert_no_events();
    assert!(!rule_class.is_executable_starlark());
    assert_eq!(rule_class.get_rule_class_type(), RuleClassType::Normal);
    with_provider(
        &my_target,
        "//extend_rule_testing:child.bzl",
        "ChildInfo",
        |my_info| {
            let srcs: Vec<String> = list_items(get_value(my_info, "srcs"))
                .into_iter()
                .map(|v| {
                    artifact_from_value(v)
                        .expect("ClassCastException: Artifact")
                        .get_filename()
                        .to_string()
                })
                .collect();
            assert_contains_exactly(srcs, &["a.parent"]);
            let names = |field: &str| -> Vec<String> {
                list_items(get_value(my_info, field))
                    .into_iter()
                    .map(|v| configured_target(v).get_label().get_name().to_string())
                    .collect()
            };
            // containsExactly("dep", "child_dep", "parent_dep").inOrder()
            assert_eq!(names("deps"), ["dep", "child_dep", "parent_dep"]);
            assert_contains_exactly(names("runtime_deps"), &["runtime_dep"]);
        },
    );
    assert!(
        BuildViewTestCase::get_starlark_provider(
            &my_target,
            "//extend_rule_testing/parent:parent.bzl",
            "ParentInfo"
        )
        .is_some()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:5479 StarlarkRuleClassFunctionsTest.extendRule_attributeAdditionalAspects
#[test]
fn extend_rule_attribute_additional_aspects() {
    let mut t = set_up();
    t.scratch.file("extend_rule_testing/parent/BUILD", &[]);
    t.scratch.file(
        "extend_rule_testing/parent/parent.bzl",
        &[r#"ParentInfo = provider()

def _aspect_impl(ctx, target):
    return []

parent_aspect = aspect(_aspect_impl)

def _impl(ctx):
    return [ParentInfo()]

parent_library = rule(
    implementation = _impl,
    extendable = True,
    attrs = {
        "srcs": attr.label_list(allow_files = [".parent"]),
        "deps": attr.label_list(aspects = [parent_aspect]),
        "tool": attr.label(providers = [ParentInfo]),
    },
)
"#],
    );
    t.scratch.file(
        "extend_rule_testing/child.bzl",
        &[
            r#"load("//extend_rule_testing/parent:parent.bzl", "parent_library")

def _aspect_impl(ctx, target):
    return []

my_aspect = aspect(_aspect_impl)

def _impl(ctx):
    return ctx.super()

my_library = rule(
    implementation = _impl,
    parent = parent_library,
    attrs = {
        "deps": attr.label_list(aspects = [my_aspect]),
        "tool": attr.label(aspects = [my_aspect]),
    },
)
"#,
        ],
    );
    t.scratch.file(
        "extend_rule_testing/BUILD",
        &[r#"load(":child.bzl", "my_library")

my_library(
    name = "my_target",
    deps = [":dep"],
)

filegroup(name = "dep")
"#],
    );

    let my_target = t
        .get_configured_target("//extend_rule_testing:my_target")
        .expect("the configured target");
    let rule_class = rule_class_of(&mut t, &my_target);
    t.assert_no_events();

    assert!(!rule_class.is_executable_starlark());
    assert_eq!(rule_class.get_rule_class_type(), RuleClassType::Normal);
    let aspect_classes = |name: &str| -> Vec<String> {
        rule_class
            .get_attribute_provider()
            .get_attribute_by_name(name)
            .get_aspect_classes()
            .iter()
            .map(|c| c.to_string())
            .collect()
    };
    assert_contains_exactly(
        aspect_classes("deps"),
        &[
            "//extend_rule_testing/parent:parent.bzl%parent_aspect",
            "//extend_rule_testing:child.bzl%my_aspect",
        ],
    );
    assert_contains_exactly(
        aspect_classes("tool"),
        &["//extend_rule_testing:child.bzl%my_aspect"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:5986 StarlarkRuleClassFunctionsTest.extendRule_controlledParameters_fail
#[test]
fn extend_rule_controlled_parameters_fail() {
    let mut t = set_up();
    let mut ev = ChildBzlEv::new();
    ev.exec(&mut t, &["def impl():", "  pass"]);
    ev.exec(&mut t, &["parent_library = rule(impl)"]);

    ev.check_eval_error(
        &mut t,
        "Omit test parameter when extending rules.",
        &["rule(impl, test = False, parent = parent_library)"],
    );
    ev.check_eval_error(
        &mut t,
        "Omit executable parameter when extending rules.",
        &["rule(impl, executable = False, parent = parent_library)"],
    );
    ev.check_eval_error(
        &mut t,
        "output_to_genfiles are not supported when extending rules (deprecated).",
        &["rule(impl, output_to_genfiles = True, parent = parent_library)"],
    );
    ev.check_eval_error(
        &mut t,
        "host_fragments are not supported when extending rules (deprecated).",
        &["rule(impl, host_fragments = ['a'], parent = parent_library)"],
    );
    ev.check_eval_error(
        &mut t,
        "_skylark_testable is not supported when extending rules.",
        &["rule(impl, _skylark_testable = True, parent = parent_library)"],
    );
    ev.check_eval_error(
        &mut t,
        "analysis_test is not supported when extending rules.",
        &["rule(impl, analysis_test = True, parent = parent_library)"],
    );

    // ev.update("config", new StarlarkConfig()): see ChildBzlEv.
    ev.check_eval_error(
        &mut t,
        "build_setting is not supported when extending rules.",
        &["rule(impl, build_setting = config.int(), parent = parent_library)"],
    );
}

/// `notExtendableError(rule)`.
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:6058 StarlarkRuleClassFunctionsTest.notExtendableError
fn not_extendable_error(rule: &str) -> String {
    format!(
        "The rule '{rule}' is not extendable. Only Starlark rules not using deprecated features \
         (like implicit outputs, output to genfiles) may be extended. Special rules like analysis \
         tests or rules using build_settings cannot be extended."
    )
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:6067 StarlarkRuleClassFunctionsTest.extendRule_notExtendable
#[test]
fn extend_rule_not_extendable() {
    let mut t = set_up();
    let mut ev = ChildBzlEv::new();
    ev.exec(&mut t, &["def impl():", "  pass"]);

    ev.exec(
        &mut t,
        &["parent_library = rule(impl, output_to_genfiles = True)"],
    );
    ev.check_eval_error(
        &mut t,
        &not_extendable_error("parent_library"),
        &["rule(impl, parent = parent_library)"],
    );

    ev.exec(
        &mut t,
        &["parent_library = rule(impl, _skylark_testable = True)"],
    );
    ev.check_eval_error(
        &mut t,
        &not_extendable_error("parent_library"),
        &["rule(impl, parent = parent_library)"],
    );

    ev.exec(&mut t, &["parent_test = rule(impl, analysis_test = True)"]);
    ev.check_eval_error(
        &mut t,
        &not_extendable_error("parent_test"),
        &["rule(impl, parent = parent_test)"],
    );

    // ev.update("config", new StarlarkConfig()): see ChildBzlEv.
    ev.exec(
        &mut t,
        &["parent_library = rule(impl, build_setting = config.int())"],
    );
    ev.check_eval_error(
        &mut t,
        &not_extendable_error("parent_library"),
        &["rule(impl, parent = parent_library)"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:6361 StarlarkRuleClassFunctionsTest.extendRule_toolchains_merged
#[test]
fn extend_rule_toolchains_merged() {
    let mut t = set_up();
    scratch_parent_rule(
        &t,
        "parent_library",
        &[&format!("toolchains = ['{CPP_TOOLCHAIN_TYPE}']")],
    );
    t.scratch.file(
        "extend_rule_testing/child.bzl",
        &[
            "load('//extend_rule_testing/parent:parent.bzl', 'parent_library')",
            "MyInfo = provider()",
            "def _impl(ctx):",
            "  ctx.super()",
            "my_library = rule(",
            "  implementation = _impl,",
            "  parent = parent_library,",
            &format!("  toolchains = ['{JAVA_TOOLCHAIN_TYPE}']"),
            ")",
        ],
    );
    t.scratch.file(
        "extend_rule_testing/BUILD",
        &[
            "load(\":child.bzl\", \"my_library\")",
            "",
            "my_library(name = \"my_target\")",
        ],
    );

    let my_target = t
        .get_configured_target("//extend_rule_testing:my_target")
        .expect("the configured target");
    let rule_class = rule_class_of(&mut t, &my_target);

    t.assert_no_events();
    assert_contains_exactly(
        rule_class
            .get_toolchain_types()
            .iter()
            .map(|r| r.toolchain_type.to_string())
            .collect(),
        &[JAVA_TOOLCHAIN_TYPE, CPP_TOOLCHAIN_TYPE],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:6396 StarlarkRuleClassFunctionsTest.extendRule_advertisedProviders_merged
#[test]
fn extend_rule_advertised_providers_merged() {
    let mut t = set_up();
    scratch_parent_rule(&t, "parent_library", &["provides = [ParentInfo]"]);
    t.scratch.file(
        "extend_rule_testing/child.bzl",
        &[
            r#"load("//extend_rule_testing/parent:parent.bzl", "ParentInfo", "parent_library")

MyInfo = provider()

def _impl(ctx):
    ctx.super()
    return [MyInfo(), ParentInfo()]

my_library = rule(
    implementation = _impl,
    parent = parent_library,
    provides = [MyInfo],
)
"#,
        ],
    );
    t.scratch.file(
        "extend_rule_testing/BUILD",
        &[
            "load(\":child.bzl\", \"my_library\")",
            "",
            "my_library(name = \"my_target\")",
        ],
    );

    let my_target = t
        .get_configured_target("//extend_rule_testing:my_target")
        .expect("the configured target");
    let rule_class = rule_class_of(&mut t, &my_target);

    t.assert_no_events();
    assert_contains_exactly(
        rule_class
            .get_advertised_providers()
            .get_starlark_providers()
            .iter()
            .map(|id| match id.get_key() {
                ProviderKey::Starlark { exported_name, .. } => exported_name.clone(),
                other => panic!("ClassCastException: {other:?} is not a StarlarkProvider.Key"),
            })
            .collect(),
        &["MyInfo", "ParentInfo"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:6437 StarlarkRuleClassFunctionsTest.extendRule_execCompatibleWith_merged
#[test]
fn extend_rule_exec_compatible_with_merged() {
    let mut t = set_up();
    let constr1 = format!("{CONSTRAINTS_PACKAGE_ROOT}cpu:x86_64");
    let constr2 = format!("{CONSTRAINTS_PACKAGE_ROOT}os:linux");
    scratch_parent_rule(
        &t,
        "parent_library",
        &[&format!("exec_compatible_with = ['{constr1}']")],
    );
    t.scratch.file(
        "extend_rule_testing/child.bzl",
        &[
            "load('//extend_rule_testing/parent:parent.bzl', 'parent_library', 'ParentInfo')",
            "MyInfo = provider()",
            "def _impl(ctx):",
            "  ctx.super()",
            "  return [MyInfo(), ParentInfo()]",
            "my_library = rule(",
            "  implementation = _impl,",
            "  parent = parent_library,",
            &format!("  exec_compatible_with = ['{constr2}']"),
            ")",
        ],
    );
    t.scratch.file(
        "extend_rule_testing/BUILD",
        &[
            "load(\":child.bzl\", \"my_library\")",
            "",
            "my_library(name = \"my_target\")",
        ],
    );

    let my_target = t
        .get_configured_target("//extend_rule_testing:my_target")
        .expect("the configured target");
    let rule_class = rule_class_of(&mut t, &my_target);

    t.assert_no_events();
    let mut actual: Vec<Label> = rule_class
        .get_execution_platform_constraints()
        .iter()
        .cloned()
        .collect();
    actual.sort();
    let mut expected = vec![
        Label::parse_canonical_unchecked(&constr1),
        Label::parse_canonical_unchecked(&constr2),
    ];
    expected.sort();
    assert_eq!(actual, expected);
}

// Regression test for b/291752414 (Digest for Starlark-defined rules is wrong for analysis_test).
// Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleClassFunctionsTest.java:6897 StarlarkRuleClassFunctionsTest.testAnalysisTestDuplicateName_differentAttrs_differentPackage
#[test]
fn test_analysis_test_duplicate_name_different_attrs_different_package() {
    let mut t = set_up();
    t.scratch.file("p/BUILD", &[]);
    t.scratch.file(
        "p/make.bzl",
        &[r#"def impl(ctx):
    return [AnalysisTestResultInfo(
        success = True,
        message = "",
    )]

def make(name, additional_string_attr_name):
    testing.analysis_test(
        name = name,
        implementation = impl,
        attrs = {additional_string_attr_name: attr.string()},
        attr_values = {additional_string_attr_name: "whatever"},
    )
"#],
    );
    t.scratch.file(
        "p1/BUILD",
        &[r#"load("//p:make.bzl", "make")

make(
    name = "my_test_target",
    additional_string_attr_name = "p1",
)
"#],
    );
    t.scratch.file(
        "p2/BUILD",
        &[r#"load("//p:make.bzl", "make")

make(
    name = "my_test_target",
    additional_string_attr_name = "p2",
)
"#],
    );
    t.scratch.file(
        "s/BUILD",
        &["test_suite(name = 'suite', tests = ['//p1:my_test_target', '//p2:my_test_target'])"],
    );

    // Confirm we can [transitively] analyze both targets together without errors.
    t.get_configured_target("//s:suite");

    // Also confirm the definition environment digests differ for the rule classes synthesized
    // under the hood for these two targets.
    let digest = |t: &mut BuildViewTestCase, label: &str| -> Option<Vec<u8>> {
        let target = t.get_target(label).unwrap_or_else(|e| panic!("{e:?}"));
        target
            .as_rule()
            .expect("ClassCastException: Rule")
            .get_rule_class_object()
            .get_rule_definition_environment_digest()
            .map(<[u8]>::to_vec)
    };
    let p1_digest = digest(&mut t, "//p1:my_test_target");
    let p2_digest = digest(&mut t, "//p2:my_test_target");
    assert_ne!(p1_digest, p2_digest);
}
