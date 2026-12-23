//! Port of `src/test/java/com/google/devtools/build/lib/skyframe/BuildOptionsScopeFunctionTest.java`.
//!
//! Not ported: `buildOptionsScopesFunction_returnsCorrectScope` (BuildOptionsScopeFunctionTest.java:110)
//! is `@Ignore`d in Java at the pin; its row is in docs/not-ported.md.
//!
//! PORT: Java's `@Before` (BuildOptionsScopeFunctionTest.java:46) injects
//! `PrecomputedValue.BASELINE_CONFIGURATION` (the default options of the provider's fragments)
//! and the mock's precomputed values into the executor. The harness builds its executor with the
//! mock's precomputed values and its own baseline, and has no injection for
//! `BASELINE_CONFIGURATION`. At the pin only `BaselineOptionsFunction` (:55) and
//! `BuildConfigurationKeyProducer` (:287) read that value; neither runs for the flag parse
//! (`createBuildOptions`, PARSED_FLAGS) or for `BuildOptionsScopeFunction`, which are all these
//! tests evaluate.
//!
//! PORT: Java's `@TestParameters` method `validScopeAttributeValues` is one test per case here,
//! named after the method and the case.

use std::sync::Arc;

use blaze_build_config::build_options::{Scope, ScopeType};
use blaze_build_config::build_options_scope_value::{BuildOptionsScopeKey, BuildOptionsScopeValue};
use blaze_cmdline::Label;
use blaze_skyframe::SkyKey;
use indexmap::IndexMap;

use crate::testing::BuildViewTestCase;

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuildOptionsScopeFunctionTest.java:73 BuildOptionsScopeFunctionTest.validScopeAttributeValues
fn valid_scope_attribute_values(scope: &str, expect_fail: bool) {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "test_flags/build_setting.bzl",
        &[r#"bool_flag = rule(
    implementation = lambda ctx: [],
    build_setting = config.bool(flag = True),
    attrs = {
        "scope": attr.string(default = "universal"),
    },
)
"#],
    );
    t.scratch.file(
        "test_flags/BUILD",
        &[&format!(
            r#"load("//test_flags:build_setting.bzl", "bool_flag")
bool_flag(
    name = "foo",
    build_setting_default = False,
    scope = "{scope}",
)
"#
        )],
    );

    if !expect_fail {
        let options = t.create_build_options(&["--//test_flags:foo=True"]);
        assert!(
            options.is_ok(),
            "{scope}: {}",
            options.err().map(|e| e.message).unwrap_or_default()
        );
    } else {
        let exception = t
            .create_build_options(&["--//test_flags:foo=True"])
            .err()
            .unwrap_or_else(|| panic!("{scope}: expected InvalidConfigurationException"));
        assert!(
            exception
                .get_message()
                .contains("Invalid \"scope\" attribute value"),
            "{scope}: {}",
            exception.get_message()
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuildOptionsScopeFunctionTest.java:73 BuildOptionsScopeFunctionTest.validScopeAttributeValues
#[test]
fn valid_scope_attribute_values_universal() {
    valid_scope_attribute_values("universal", /* expect_fail= */ false);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuildOptionsScopeFunctionTest.java:73 BuildOptionsScopeFunctionTest.validScopeAttributeValues
#[test]
fn valid_scope_attribute_values_target() {
    valid_scope_attribute_values("target", /* expect_fail= */ false);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuildOptionsScopeFunctionTest.java:73 BuildOptionsScopeFunctionTest.validScopeAttributeValues
#[test]
fn valid_scope_attribute_values_project() {
    valid_scope_attribute_values("project", /* expect_fail= */ false);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuildOptionsScopeFunctionTest.java:73 BuildOptionsScopeFunctionTest.validScopeAttributeValues
#[test]
fn valid_scope_attribute_values_badvalue() {
    valid_scope_attribute_values("badvalue", /* expect_fail= */ true);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuildOptionsScopeFunctionTest.java:73 BuildOptionsScopeFunctionTest.validScopeAttributeValues
#[test]
fn valid_scope_attribute_values_default() {
    // Valid internal value but can't be set by users.
    valid_scope_attribute_values("default", /* expect_fail= */ true);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuildOptionsScopeFunctionTest.java:189 BuildOptionsScopeFunctionTest.buildOptionsScopesFunction_doesNotErrorOut_whenNoProjectFile
#[test]
fn build_options_scopes_function_does_not_error_out_when_no_project_file() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "test_flags/build_setting.bzl",
        &[r#"bool_flag = rule(
    implementation = lambda ctx: [],
    build_setting = config.bool(flag = True),
    attrs = {
        "scope": attr.string(default = "universal"),
    },
)
"#],
    );
    t.scratch.file(
        "test_flags/BUILD",
        &[r#"load("//test_flags:build_setting.bzl", "bool_flag")
bool_flag(
    name = "foo",
    build_setting_default = False,
    scope = "project",
)
"#],
    );
    t.set_build_language_options(&["--experimental_enable_scl_dialect=true"]);
    let build_options_without_scopes = t
        .create_build_options(&["--//test_flags:foo=True"])
        .unwrap_or_else(|e| panic!("InvalidConfigurationException: {}", e.message));
    let scoped_flags = vec![Label::parse_canonical_unchecked("//test_flags:foo")];
    let key = BuildOptionsScopeKey::create(Arc::new(build_options_without_scopes), scoped_flags);

    let build_options_scope_value = execute_function(&mut t, &key);

    // Java wraps this comparison in `assertThat(...)` without calling a check on the subject, so
    // it asserts nothing; the test passes when `executeFunction` does not throw.
    let mut expected = IndexMap::new();
    expected.insert(
        Label::parse_canonical_unchecked("//test_flags:foo"),
        Scope::new(ScopeType::PROJECT, None),
    );
    let _unused = *build_options_scope_value.get_fully_resolved_scopes() == expected;
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/BuildOptionsScopeFunctionTest.java:229 BuildOptionsScopeFunctionTest.executeFunction
fn execute_function(
    t: &mut BuildViewTestCase,
    key: &BuildOptionsScopeKey,
) -> Arc<BuildOptionsScopeValue> {
    let result = t.evaluate(&[SkyKey::new(key.clone())], /* keep_going= */ false);
    if result.has_error() {
        panic!(
            "{}",
            result
                .get_first_error()
                .and_then(|e| e.get_exception())
                .map(|e| e.to_string())
                .unwrap_or_else(|| "error without exception".to_owned())
        );
    }
    result.get(key).expect("value")
}
