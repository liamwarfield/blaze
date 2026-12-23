//! Port of `src/test/java/com/google/devtools/build/lib/packages/BazelStarlarkEnvironmentTest.java`.
//!
//! PORT: Java's test is a `BuildViewTestCase` whose only use of the harness is the rule class
//! provider it builds (`createRuleClassProvider`) and the Starlark environment of that provider
//! (`setUp`). Each test here builds the same provider with the provider builder and reads its
//! environment; no package is loaded.
//!
//! PORT: Java's predeclared maps hold `Object`s and the test injects Java strings. Blaze's maps
//! hold frozen Starlark values, so the injected strings are frozen Starlark strings, and
//! `Map.equals` is Starlark equality of each value.

// Java: src/test/java/com/google/devtools/build/lib/packages/BazelStarlarkEnvironmentTest.java:37 BazelStarlarkEnvironmentTest

use std::collections::HashMap;
use std::sync::Arc;

use blaze_packages::builtins::bazel_starlark_environment::{
    BazelStarlarkEnvironment, InjectionException,
};
use blaze_packages::builtins::env::freeze_value;
use blaze_packages::builtins::{EnvEntry, StarlarkEnv};
use blaze_starlark::structs::StarlarkInfo;
use starlark::values::{FrozenValue, OwnedFrozenValue};

use crate::testing::test_rule_class_provider::{
    ConfiguredRuleClassProviderBuilder, MockRule, TestRuleClassProvider,
};

// Java: src/test/java/com/google/devtools/build/lib/packages/BazelStarlarkEnvironmentTest.java:39 BazelStarlarkEnvironmentTest.OVERRIDABLE_RULE
fn overridable_rule() -> MockRule {
    MockRule::new(|| MockRule::define("overridable_rule", Vec::new()))
}

/// A frozen Starlark string (the test's Java string values).
fn string_value(s: &'static str) -> OwnedFrozenValue {
    freeze_value(move |module| module.heap().alloc(s))
}

/// `ImmutableMap.of(k1, v1, ...)` of strings.
fn map(entries: &[(&str, &'static str)]) -> StarlarkEnv {
    entries
        .iter()
        .map(|(k, v)| ((*k).to_owned(), EnvEntry::plain(string_value(v))))
        .collect()
}

/// `ImmutableList.of(...)`.
fn list(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

/// The frozen value held by `owned`.
fn frozen(owned: &OwnedFrozenValue) -> FrozenValue {
    // SAFETY: the value is read only while `owned`, which keeps its frozen heap alive, lives.
    unsafe { owned.unchecked_frozen_value() }
}

/// `assertThat(env).containsEntry(key, value)` for a string value.
fn assert_contains_entry(env: &StarlarkEnv, key: &str, value: &str) {
    let entry = env
        .get(key)
        .unwrap_or_else(|| panic!("no entry for {key:?}"));
    assert_eq!(
        frozen(&entry.value).to_value().unpack_str(),
        Some(value),
        "{key}"
    );
}

/// `((Structure) env.get("native")).getValue(field)`.
fn native_field(env: &StarlarkEnv, field: &str) -> OwnedFrozenValue {
    let native = &env.get("native").expect("no entry for \"native\"").value;
    let v = frozen(native).to_value();
    let value = StarlarkInfo::from_value(v)
        .unwrap_or_else(|| {
            panic!(
                "java.lang.ClassCastException: {} is not a Structure",
                v.get_type()
            )
        })
        .get_field(field)
        .unwrap_or_else(|| panic!("native has no field {field:?}"))
        .unpack_frozen()
        .expect("a field of a frozen struct is frozen");
    native.map(|_| value)
}

/// `value.toString()`.
fn to_string(value: &OwnedFrozenValue) -> String {
    frozen(value).to_value().to_str()
}

struct Fixture {
    starlark_env: Arc<BazelStarlarkEnvironment>,
}

// Java: src/test/java/com/google/devtools/build/lib/packages/BazelStarlarkEnvironmentTest.java:49 BazelStarlarkEnvironmentTest.createRuleClassProvider
// Java: src/test/java/com/google/devtools/build/lib/packages/BazelStarlarkEnvironmentTest.java:44 BazelStarlarkEnvironmentTest.setUp
fn set_up() -> Fixture {
    // Add a fake rule and top-level symbol to override.
    let mut builder = ConfiguredRuleClassProviderBuilder::new();
    // Read overridable_rule as standing in for a real rule such as cc_library, and
    // overridable_symbol for a real symbol such as CcInfo.
    builder
        .add_rule_definition(overridable_rule())
        .add_bzl_toplevel(
            "overridable_symbol",
            EnvEntry::plain(string_value("original_value")),
        )
        .add_bzl_toplevel(
            "another_overridable_symbol",
            EnvEntry::plain(string_value("another_original_value")),
        );
    TestRuleClassProvider::add_standard_rules(&mut builder);
    let rule_class_provider = builder.build();
    Fixture {
        starlark_env: rule_class_provider.get_bazel_starlark_environment().clone(),
    }
}

impl Fixture {
    /// `assertBuildBzlInjectionFailure`: injection for a BUILD-loaded .bzl file fails with an
    /// error containing `message`; the overrides list is empty.
    // Java: src/test/java/com/google/devtools/build/lib/packages/BazelStarlarkEnvironmentTest.java:99 BazelStarlarkEnvironmentTest.assertBuildBzlInjectionFailure
    fn assert_build_bzl_injection_failure(
        &self,
        exported_toplevels: StarlarkEnv,
        exported_rules: StarlarkEnv,
        message: &str,
    ) {
        let ex: InjectionException = match self.starlark_env.create_build_bzl_env_using_injection(
            &exported_toplevels,
            &exported_rules,
            /* overrides_list= */ &[],
        ) {
            Err(ex) => ex,
            Ok(_) => panic!("expected an InjectionException containing {message:?}"),
        };
        assert!(
            ex.0.contains(message),
            "{:?} does not contain {message:?}",
            ex.0
        );
    }

    /// `assertBuildInjectionFailure`: injection for a BUILD file fails with an error containing
    /// `message`; the overrides list is empty.
    // Java: src/test/java/com/google/devtools/build/lib/packages/BazelStarlarkEnvironmentTest.java:114 BazelStarlarkEnvironmentTest.assertBuildInjectionFailure
    fn assert_build_injection_failure(&self, exported_rules: StarlarkEnv, message: &str) {
        let ex: InjectionException = match self
            .starlark_env
            .create_build_env_using_injection(&exported_rules, /* overrides_list= */ &[])
        {
            Err(ex) => ex,
            Ok(_) => panic!("expected an InjectionException containing {message:?}"),
        };
        assert!(
            ex.0.contains(message),
            "{:?} does not contain {message:?}",
            ex.0
        );
    }
}

// The next two tests guard, until BUILD- and MODULE-loaded .bzl files share one environment
// (upstream issue 11954), against the two drifting apart.

// Java: src/test/java/com/google/devtools/build/lib/packages/BazelStarlarkEnvironmentTest.java:68 BazelStarlarkEnvironmentTest.buildAndModuleBzlEnvsDeclareSameNames
#[test]
fn build_and_module_bzl_envs_declare_same_names() {
    let f = set_up();
    let mut build: Vec<&String> = f
        .starlark_env
        .get_uninjected_build_bzl_env()
        .keys()
        .collect();
    let mut module: Vec<&String> = f
        .starlark_env
        .get_uninjected_module_bzl_env()
        .keys()
        .collect();
    // containsExactlyElementsIn: the same elements, in any order.
    build.sort();
    module.sort();
    assert_eq!(build, module);
}

// Java: src/test/java/com/google/devtools/build/lib/packages/BazelStarlarkEnvironmentTest.java:74 BazelStarlarkEnvironmentTest.buildAndModuleBzlEnvsAreSameExceptForNative
#[test]
fn build_and_module_bzl_envs_are_same_except_for_native() {
    let f = set_up();
    let mut build_bzl_env: HashMap<String, OwnedFrozenValue> = f
        .starlark_env
        .get_uninjected_build_bzl_env()
        .iter()
        .map(|(k, e)| (k.clone(), e.value.clone()))
        .collect();
    build_bzl_env.remove("native");
    let mut module_bzl_env: HashMap<String, OwnedFrozenValue> = f
        .starlark_env
        .get_uninjected_module_bzl_env()
        .iter()
        .map(|(k, e)| (k.clone(), e.value.clone()))
        .collect();
    module_bzl_env.remove("native");

    let mut build_keys: Vec<&String> = build_bzl_env.keys().collect();
    let mut module_keys: Vec<&String> = module_bzl_env.keys().collect();
    build_keys.sort();
    module_keys.sort();
    assert_eq!(build_keys, module_keys);
    for (key, build_value) in &build_bzl_env {
        let module_value = &module_bzl_env[key];
        let equal = frozen(build_value)
            .to_value()
            .equals(frozen(module_value).to_value())
            .unwrap_or(false);
        assert!(equal, "values for {key:?} differ");
    }
}

// Java: src/test/java/com/google/devtools/build/lib/packages/BazelStarlarkEnvironmentTest.java:85 BazelStarlarkEnvironmentTest.builtinsBzlEnv
#[test]
fn builtins_bzl_env() {
    let f = set_up();
    let env = f.starlark_env.get_builtins_bzl_env();
    // Can see general toplevel symbols.
    assert!(env.contains_key("rule"));
    // Cannot see rule-specific toplevel symbols.
    assert!(!env.contains_key("overridable_symbol"));
    // Has the special builtins-internal module.
    assert!(env.contains_key("_builtins"));
}

// Java: src/test/java/com/google/devtools/build/lib/packages/BazelStarlarkEnvironmentTest.java:125 BazelStarlarkEnvironmentTest.buildBzlInjection
#[test]
fn build_bzl_injection() {
    let f = set_up();
    let env = f
        .starlark_env
        .create_build_bzl_env_using_injection(
            &map(&[("overridable_symbol", "new_value")]),
            &map(&[("overridable_rule", "new_rule")]),
            /* overrides_list= */ &[],
        )
        .unwrap();
    assert_contains_entry(&env, "overridable_symbol", "new_value");
    assert_eq!(
        frozen(&native_field(&env, "overridable_rule"))
            .to_value()
            .unpack_str(),
        Some("new_rule")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/BazelStarlarkEnvironmentTest.java:136 BazelStarlarkEnvironmentTest.buildInjection
#[test]
fn build_injection() {
    let f = set_up();
    let env = f
        .starlark_env
        .create_build_env_using_injection(
            &map(&[("overridable_rule", "new_rule")]),
            /* overrides_list= */ &[],
        )
        .unwrap();
    assert_contains_entry(&env, "overridable_rule", "new_rule");
}

// Java: src/test/java/com/google/devtools/build/lib/packages/BazelStarlarkEnvironmentTest.java:145 BazelStarlarkEnvironmentTest.injectedNameMustOverrideExistingName_toplevel
#[test]
fn injected_name_must_override_existing_name_toplevel() {
    let f = set_up();
    f.assert_build_bzl_injection_failure(
        map(&[("brand_new_toplevel", "foo")]),
        map(&[]),
        "Injected top-level symbol 'brand_new_toplevel' must override an existing one by that \
         name",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/BazelStarlarkEnvironmentTest.java:154 BazelStarlarkEnvironmentTest.injectedNameMustOverrideExistingName_rule
#[test]
fn injected_name_must_override_existing_name_rule() {
    let f = set_up();
    f.assert_build_bzl_injection_failure(
        map(&[]),
        map(&[("brand_new_rule", "foo")]),
        "Injected rule 'brand_new_rule' must override an existing one by that name",
    );
    f.assert_build_injection_failure(
        map(&[("brand_new_rule", "foo")]),
        "Injected rule 'brand_new_rule' must override an existing one by that name",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/BazelStarlarkEnvironmentTest.java:165 BazelStarlarkEnvironmentTest.cannotInjectGeneralSymbol_toplevel
#[test]
fn cannot_inject_general_symbol_toplevel() {
    let f = set_up();
    f.assert_build_bzl_injection_failure(
        map(&[("provider", "new_builtin")]),
        map(&[]),
        "Cannot override 'provider' with an injected top-level symbol",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/BazelStarlarkEnvironmentTest.java:173 BazelStarlarkEnvironmentTest.cannotInjectGeneralSymbol_nativeField
#[test]
fn cannot_inject_general_symbol_native_field() {
    let f = set_up();
    // A native field for .bzl files is a top-level symbol for BUILD files.
    f.assert_build_bzl_injection_failure(
        map(&[]),
        map(&[("glob", "new_builtin")]),
        "Cannot override 'glob' with an injected rule",
    );
    f.assert_build_injection_failure(
        map(&[("glob", "new_builtin")]),
        "Cannot override 'glob' with an injected rule",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/BazelStarlarkEnvironmentTest.java:184 BazelStarlarkEnvironmentTest.cannotInjectGeneralSymbol_nativeModuleItself
#[test]
fn cannot_inject_general_symbol_native_module_itself() {
    let f = set_up();
    f.assert_build_bzl_injection_failure(
        map(&[("native", "new_builtin")]),
        map(&[]),
        "Cannot override 'native' with an injected top-level symbol",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/BazelStarlarkEnvironmentTest.java:192 BazelStarlarkEnvironmentTest.cannotInjectGeneralSymbol_universe
#[test]
fn cannot_inject_general_symbol_universe() {
    let f = set_up();
    f.assert_build_bzl_injection_failure(
        map(&[("len", "new_builtin")]),
        map(&[]),
        "Cannot override 'len' with an injected top-level symbol",
    );
    f.assert_build_injection_failure(
        map(&[("len", "new_builtin")]),
        "Cannot override 'len' with an injected rule",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/BazelStarlarkEnvironmentTest.java:202 BazelStarlarkEnvironmentTest.injectionStatus_respectsDefault
#[test]
fn injection_status_respects_default() {
    let f = set_up();
    let env = f
        .starlark_env
        .create_build_bzl_env_using_injection(
            &map(&[
                ("+overridable_symbol", "new_value"),
                ("-another_overridable_symbol", "another_new_value"),
            ]),
            &map(&[("-overridable_rule", "new_rule")]),
            /* overrides_list= */ &[],
        )
        .unwrap();
    assert_contains_entry(&env, "overridable_symbol", "new_value");
    assert_contains_entry(&env, "another_overridable_symbol", "another_original_value");
    // The original rule object is not at hand, so its string form is checked instead.
    let overridable_rule_value = native_field(&env, "overridable_rule");
    assert!(
        to_string(&overridable_rule_value).contains("overridable_rule"),
        "{}",
        to_string(&overridable_rule_value)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/BazelStarlarkEnvironmentTest.java:220 BazelStarlarkEnvironmentTest.injectionStatus_canBeOverridden
#[test]
fn injection_status_can_be_overridden() {
    let f = set_up();
    let env = f
        .starlark_env
        .create_build_bzl_env_using_injection(
            &map(&[
                ("+overridable_symbol", "new_value"),
                ("-another_overridable_symbol", "another_new_value"),
            ]),
            &map(&[("-overridable_rule", "new_rule")]),
            &list(&[
                "-overridable_symbol",
                "+another_overridable_symbol",
                "+overridable_rule",
            ]),
        )
        .unwrap();
    assert_contains_entry(&env, "overridable_symbol", "original_value");
    assert_contains_entry(&env, "another_overridable_symbol", "another_new_value");
    assert_eq!(
        frozen(&native_field(&env, "overridable_rule"))
            .to_value()
            .unpack_str(),
        Some("new_rule")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/BazelStarlarkEnvironmentTest.java:237 BazelStarlarkEnvironmentTest.injectionStatus_cannotBeOverriddenForUnprefixedKeys
#[test]
fn injection_status_cannot_be_overridden_for_unprefixed_keys() {
    let f = set_up();
    let env = f
        .starlark_env
        .create_build_bzl_env_using_injection(
            &map(&[
                ("overridable_symbol", "new_value"),
                ("another_overridable_symbol", "another_new_value"),
            ]),
            &map(&[]),
            &list(&["+overridable_symbol", "-another_overridable_symbol"]),
        )
        .unwrap();
    // Neither override applies: the keys carry no prefix.
    assert_contains_entry(&env, "overridable_symbol", "new_value");
    assert_contains_entry(&env, "another_overridable_symbol", "another_new_value");
}

// Java: src/test/java/com/google/devtools/build/lib/packages/BazelStarlarkEnvironmentTest.java:253 BazelStarlarkEnvironmentTest.injectionStatus_overridingUnknownKeysIsNoop
#[test]
fn injection_status_overriding_unknown_keys_is_noop() {
    let f = set_up();
    let env = f
        .starlark_env
        .create_build_bzl_env_using_injection(
            &map(&[("-overridable_symbol", "new_value")]),
            &map(&[]),
            &list(&[
                "+overridable_symbol",
                "+unknown_symbol",
                "-another_unknown_symbol",
            ]),
        )
        .unwrap();
    assert_contains_entry(&env, "overridable_symbol", "new_value");
}

// Java: src/test/java/com/google/devtools/build/lib/packages/BazelStarlarkEnvironmentTest.java:264 BazelStarlarkEnvironmentTest.injectionStatus_lastOverrideTakesPrecedence
#[test]
fn injection_status_last_override_takes_precedence() {
    let f = set_up();
    let env = f
        .starlark_env
        .create_build_bzl_env_using_injection(
            &map(&[("-overridable_symbol", "new_value")]),
            &map(&[]),
            &list(&["+overridable_symbol", "-overridable_symbol"]),
        )
        .unwrap();
    assert_contains_entry(&env, "overridable_symbol", "original_value");
}

// Java: src/test/java/com/google/devtools/build/lib/packages/BazelStarlarkEnvironmentTest.java:275 BazelStarlarkEnvironmentTest.injectionStatus_invalidOverrideItem_empty
#[test]
fn injection_status_invalid_override_item_empty() {
    let f = set_up();
    let ex = match f.starlark_env.create_build_bzl_env_using_injection(
        &map(&[]),
        &map(&[]),
        &list(&[""]),
    ) {
        Err(ex) => ex,
        Ok(_) => panic!("expected an InjectionException"),
    };
    assert!(
        ex.0.contains("Invalid injection override item: ''"),
        "{:?}",
        ex.0
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/BazelStarlarkEnvironmentTest.java:286 BazelStarlarkEnvironmentTest.injectionStatus_invalidOverrideItem_unprefixed
#[test]
fn injection_status_invalid_override_item_unprefixed() {
    let f = set_up();
    let ex = match f.starlark_env.create_build_bzl_env_using_injection(
        &map(&[]),
        &map(&[]),
        &list(&["foo"]),
    ) {
        Err(ex) => ex,
        Ok(_) => panic!("expected an InjectionException"),
    };
    assert!(
        ex.0.contains("Invalid injection override item: 'foo'"),
        "{:?}",
        ex.0
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/BazelStarlarkEnvironmentTest.java:297 BazelStarlarkEnvironmentTest.injectionStatus_appliesToBuildFiles
#[test]
fn injection_status_applies_to_build_files() {
    let f = set_up();
    let env = f
        .starlark_env
        .create_build_env_using_injection(
            &map(&[("+overridable_rule", "new_rule")]),
            &list(&["-overridable_rule"]),
        )
        .unwrap();
    // The original rule object is not at hand, so its string form is checked instead.
    let value = &env
        .get("overridable_rule")
        .expect("no entry for \"overridable_rule\"")
        .value;
    assert!(
        to_string(value).contains("overridable_rule"),
        "{}",
        to_string(value)
    );
}
