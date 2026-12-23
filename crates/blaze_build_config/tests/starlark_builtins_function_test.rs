//! Port of `src/test/java/com/google/devtools/build/lib/skyframe/StarlarkBuiltinsFunctionTest.java`
//! (a `BuildViewTestCase`).

use blaze_packages::builtins::EnvEntry;
use blaze_packages::builtins::env::{StarlarkEnv, freeze_value};
use blaze_sky_loading::bzl_load::BzlLoadKey;
use blaze_sky_loading::starlark_builtins::{
    BuiltinsFailedException, StarlarkBuiltinsKey, exports_entrypoint_key,
};
use blaze_sky_top::testing::BuildViewTestCase;
use blaze_sky_top::testing::test_rule_class_provider::{
    ConfiguredRuleClassProviderBuilder, MockRule, TestRuleClassProvider,
};
use blaze_skyframe::{EvaluationResult, SkyKey};
use starlark::environment::Module;

// Java: src/test/java/com/google/devtools/build/lib/skyframe/StarlarkBuiltinsFunctionTest.java:38 StarlarkBuiltinsFunctionTest.OVERRIDABLE_RULE
fn overridable_rule() -> MockRule {
    MockRule::new(|| MockRule::define("overridable_rule", Vec::new()))
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/StarlarkBuiltinsFunctionTest.java:39 StarlarkBuiltinsFunctionTest.JUST_A_RULE
fn just_a_rule() -> MockRule {
    MockRule::new(|| MockRule::define("just_a_rule", Vec::new()))
}

fn string_entry(s: &'static str) -> EnvEntry {
    EnvEntry::plain(freeze_value(move |m| m.heap().alloc(s)))
}

/// The test case with Java's `createRuleClassProvider`.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/StarlarkBuiltinsFunctionTest.java:42 StarlarkBuiltinsFunctionTest.createRuleClassProvider
fn new_test() -> BuildViewTestCase {
    // Add a fake rule and top-level symbol to override.
    let mut builder = ConfiguredRuleClassProviderBuilder::new();
    builder
        .add_rule_definition(overridable_rule())
        .add_rule_definition(just_a_rule())
        .add_bzl_toplevel("overridable_symbol", string_entry("original_value"))
        .add_bzl_toplevel("just_a_symbol", string_entry("another_value"));
    TestRuleClassProvider::add_standard_rules(&mut builder);
    let mut t = BuildViewTestCase::new();
    t.use_rule_class_provider(builder.build());
    t
}

/// `StarlarkBuiltinsValue.key()`: `Key.INSTANCE`, without autoloads
/// (StarlarkBuiltinsValue.java:143).
fn builtins_key() -> StarlarkBuiltinsKey {
    StarlarkBuiltinsKey::key(false)
}

/// Sets up exports.bzl with the given contents and evaluates the `@_builtins`.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/StarlarkBuiltinsFunctionTest.java:58 StarlarkBuiltinsFunctionTest.evalBuiltins
fn eval_builtins(t: &mut BuildViewTestCase, lines: &[&str]) -> EvaluationResult {
    t.scratch.file("tools/builtins_staging/exports.bzl", lines);
    t.set_build_language_options(&["--experimental_builtins_bzl_path=tools/builtins_staging"]);

    let key = builtins_key();
    t.evaluate(&[SkyKey::new(key)], /* keep_going= */ false)
}

/// Sets up exports.bzl with the given contents, evaluates the `@_builtins`, and asserts that a
/// BuiltinsFailedException is raised with the given message.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/StarlarkBuiltinsFunctionTest.java:71 StarlarkBuiltinsFunctionTest.assertBuiltinsFailure
fn assert_builtins_failure(t: &mut BuildViewTestCase, message: &str, lines: &[&str]) {
    t.reporter.remove_handler(&t.fail_fast_handler);
    let result = eval_builtins(t, lines);

    let key = SkyKey::new(builtins_key());
    assert!(result.has_error(), "FAILED: hasError: {result:?}");
    let error = result
        .get_error(&key)
        .unwrap_or_else(|| panic!("FAILED: no error for {key:?}: {result:?}"));
    assert!(
        !error.is_transitively_transient(),
        "FAILED: expected not to be transient"
    );
    let ex = error
        .get_exception()
        .unwrap_or_else(|| panic!("FAILED: no exception: {error:?}"));
    let ex = ex
        .downcast_ref::<BuiltinsFailedException>()
        .unwrap_or_else(|| panic!("FAILED: not a BuiltinsFailedException: {ex:?}"));
    assert!(
        ex.get_message().contains(message),
        "FAILED: {:?} does not contain {message:?}",
        ex.get_message()
    );
}

/// The string value of `env[name]`, if it is a string.
fn string_value(env: &StarlarkEnv, name: &str) -> Option<String> {
    let entry = env.get(name)?;
    Module::with_temp_heap(|m| {
        m.heap()
            .access_owned_frozen_value(&entry.value)
            .unpack_str()
            .map(str::to_owned)
    })
}

/// `((Structure) env.get("native")).getValue(field)` as a string, and `getFieldNames()`.
fn native_field_and_names(env: &StarlarkEnv, field: &str) -> (Option<String>, Vec<String>) {
    let entry = env.get("native").expect("FAILED: no 'native'");
    Module::with_temp_heap(|m| {
        let native = m.heap().access_owned_frozen_value(&entry.value);
        let value = native
            .get_attr(field, m.heap())
            .unwrap_or_else(|e| panic!("native.{field}: {e:?}"))
            .and_then(|v| v.unpack_str().map(str::to_owned));
        (value, native.dir_attr())
    })
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/StarlarkBuiltinsFunctionTest.java:84 StarlarkBuiltinsFunctionTest.successfulEvaluation
#[test]
fn successful_evaluation() {
    let mut t = new_test();
    let result = eval_builtins(
        &mut t,
        &[
            "exported_toplevels = {'overridable_symbol': 'new_value'}",
            "exported_rules = {'overridable_rule': 'new_rule'}",
            "exported_to_java = {'for_native_code': 'secret_sauce'}",
        ],
    );

    let key = builtins_key();
    assert!(!result.has_error(), "FAILED: hasNoError: {result:?}");
    let value = result.get(&key).expect("the StarlarkBuiltinsValue");

    // Universe symbols are omitted (they're added by the interpreter).
    assert!(!value.predeclared_for_build_bzl.contains_key("print"));
    // General Bazel symbols are present.
    assert!(value.predeclared_for_build_bzl.contains_key("rule"));
    // Non-overridden rule-specific symbols are present.
    assert!(
        value
            .predeclared_for_build_bzl
            .contains_key("just_a_symbol")
    );
    // Overridden symbol.
    assert_eq!(
        string_value(&value.predeclared_for_build_bzl, "overridable_symbol").as_deref(),
        Some("new_value")
    );
    // Overridden native field.
    let (overridable_rule, native_field_names) =
        native_field_and_names(&value.predeclared_for_build_bzl, "overridable_rule");
    assert_eq!(overridable_rule.as_deref(), Some("new_rule"));
    assert!(native_field_names.contains(&"just_a_rule".to_owned()));

    // Analogous assertions for build files.
    assert!(!value.predeclared_for_build.contains_key("print"));
    assert!(value.predeclared_for_build.contains_key("glob"));
    assert_eq!(
        string_value(&value.predeclared_for_build, "overridable_rule").as_deref(),
        Some("new_rule")
    );
    assert!(value.predeclared_for_build.contains_key("just_a_rule"));

    // Stuff for native rules.
    let exported_to_java: Vec<(String, Option<String>)> = value
        .exported_to_java
        .keys()
        .map(|k| (k.clone(), string_value(&value.exported_to_java, k)))
        .collect();
    assert_eq!(
        exported_to_java,
        vec![(
            "for_native_code".to_owned(),
            Some("secret_sauce".to_owned())
        )]
    );

    // Digest should be same as the exports file.
    let exports_key: BzlLoadKey = exports_entrypoint_key();
    let exports_result = t.evaluate(
        &[SkyKey::new(exports_key.clone())],
        /* keep_going= */ false,
    );
    let exports_digest = exports_result
        .get(&exports_key)
        .expect("the exports BzlLoadValue")
        .get_transitive_digest()
        .to_vec();
    assert_eq!(value.transitive_digest, exports_digest);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/StarlarkBuiltinsFunctionTest.java:131 StarlarkBuiltinsFunctionTest.exportsDictMustExist
#[test]
fn exports_dict_must_exist() {
    let mut t = new_test();
    assert_builtins_failure(
        &mut t,
        "Failed to apply declared builtins: expected a 'exported_rules' dictionary to be defined",
        &[
            "exported_toplevels = {}",
            "# exported_rules missing",
            "exported_to_java = {}",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/StarlarkBuiltinsFunctionTest.java:141 StarlarkBuiltinsFunctionTest.exportsDictMustBeDict
#[test]
fn exports_dict_must_be_dict() {
    let mut t = new_test();
    assert_builtins_failure(
        &mut t,
        "Failed to apply declared builtins: got NoneType for 'exported_rules dict', want dict",
        &[
            "exported_toplevels = {}",
            "exported_rules = None",
            "exported_to_java = {}",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/StarlarkBuiltinsFunctionTest.java:151 StarlarkBuiltinsFunctionTest.exportsDictKeyMustBeString
#[test]
fn exports_dict_key_must_be_string() {
    let mut t = new_test();
    assert_builtins_failure(
        &mut t,
        "Failed to apply declared builtins: got dict<int, string> for 'exported_rules dict', want dict<string, unknown>",
        &[
            "exported_toplevels = {}",
            "exported_rules = {1: 'a'}",
            "exported_to_java = {}",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/StarlarkBuiltinsFunctionTest.java:162 StarlarkBuiltinsFunctionTest.cannotOverrideGeneralSymbol
#[test]
fn cannot_override_general_symbol() {
    let mut t = new_test();
    assert_builtins_failure(
        &mut t,
        "Failed to apply declared builtins: Cannot override 'glob' with an injected rule",
        &[
            "exported_toplevels = {}",
            "exported_rules = {'glob': 'new_builtin'}",
            "exported_to_java = {}",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/StarlarkBuiltinsFunctionTest.java:172 StarlarkBuiltinsFunctionTest.parseErrorInExportsHandledGracefully
#[test]
fn parse_error_in_exports_handled_gracefully() {
    let mut t = new_test();
    assert_builtins_failure(
        &mut t,
        "Failed to load builtins sources: compilation of module 'exports.bzl' (internal) failed",
        &[
            "exported_toplevels = {}",
            "exported_rules = {}",
            "exported_to_java = {}",
            "asdf asdf  # <-- parse error",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/StarlarkBuiltinsFunctionTest.java:183 StarlarkBuiltinsFunctionTest.evalErrorInExportsHandledGracefully
#[test]
fn eval_error_in_exports_handled_gracefully() {
    let mut t = new_test();
    assert_builtins_failure(
        &mut t,
        "Failed to load builtins sources: initialization of module 'exports.bzl' (internal) failed",
        &[
            "exported_toplevels = {}",
            "exported_rules = {}",
            "exported_to_java = {}",
            "1 // 0  # <-- dynamic error",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/StarlarkBuiltinsFunctionTest.java:194 StarlarkBuiltinsFunctionTest.builtinsBzlCannotAccessNative
#[test]
fn builtins_bzl_cannot_access_native() {
    let mut t = new_test();
    assert_builtins_failure(
        &mut t,
        "compilation of module 'exports.bzl' (internal) failed",
        &[
            "native.overridable_rule",
            "exported_toplevels = {}",
            "exported_rules = {}",
            "exported_to_java = {}",
        ],
    );
    t.assert_contains_event("name 'native' is not defined");
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/StarlarkBuiltinsFunctionTest.java:206 StarlarkBuiltinsFunctionTest.builtinsBzlCannotAccessRuleSpecificSymbol
#[test]
fn builtins_bzl_cannot_access_rule_specific_symbol() {
    let mut t = new_test();
    assert_builtins_failure(
        &mut t,
        "compilation of module 'exports.bzl' (internal) failed",
        &[
            "overridable_symbol",
            "exported_toplevels = {}",
            "exported_rules = {}",
            "exported_to_java = {}",
        ],
    );
    t.assert_contains_event("name 'overridable_symbol' is not defined");
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/StarlarkBuiltinsFunctionTest.java:218 StarlarkBuiltinsFunctionTest.builtinsBzlCanAccessBuiltinsInternalModule
#[test]
fn builtins_bzl_can_access_builtins_internal_module() {
    let mut t = new_test();
    let result = eval_builtins(
        &mut t,
        &[
            "print(_builtins)",
            "",
            "exported_toplevels = {}",
            "exported_rules = {}",
            "exported_to_java = {}",
        ],
    );
    assert!(!result.has_error(), "FAILED: hasNoError: {result:?}");
    t.assert_contains_event("<_builtins module>");
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/StarlarkBuiltinsFunctionTest.java:231 StarlarkBuiltinsFunctionTest.regularBzlCannotAccessBuiltinsInternalModule
#[test]
fn regular_bzl_cannot_access_builtins_internal_module() {
    let mut t = new_test();
    t.scratch
        .file("pkg/BUILD", &["load(':dummy.bzl', 'dummy_symbol')"]);
    t.scratch
        .file("pkg/dummy.bzl", &["_builtins", "dummy_symbol = None"]);

    t.reporter.remove_handler(&t.fail_fast_handler);
    t.get_configured_target("//pkg:BUILD");
    t.assert_contains_event("name '_builtins' is not defined");
}
