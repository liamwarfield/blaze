//! Blaze-only tests of `SyntheticAttributeHashCalculator.compute`'s recovery from an
//! `IllegalArgumentException` thrown by a computed default
//! (SyntheticAttributeHashCalculator.java:97-111). Java's `SyntheticAttributeHashCalculatorTest`
//! has no such case; these run on mock rules whose computed defaults read attributes they do not
//! declare as dependencies (the mistake Java's comment there names).
//!
//! Loading already evaluates every native computed default once
//! (AttributeProvider.java:434 `getPossibleValues`, through the map-backed mapper, which throws on
//! the same reads), so a computed default that fails there never reaches the calculator. Each
//! computed default here therefore fails only once its test has loaded the rule and turned its
//! switch on; each test loads its own package, so no other test's load sees a switch on.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use blaze_packages::attribute::attribute_map::AttributeMap;
use blaze_packages::attribute::computed_default::ComputedDefault;
use blaze_packages::target::Rule;
use blaze_packages::types::attr_value::AttrValue;
use blaze_packages::types::type_::Type;
use blaze_query::query::output::synthetic_attribute_hash_calculator::SyntheticAttributeHashCalculator;
use blaze_util::server_logger::Level;
use blaze_vfs::DigestHashFunction;

use crate::testing::BuildViewTestCase;
use crate::testing::test_rule_class_provider::{
    ConfiguredRuleClassProviderBuilder, MockRule, TestRuleClassProvider, attribute,
};

const CALCULATOR_CLASS: &str =
    "com.google.devtools.build.lib.query2.query.output.SyntheticAttributeHashCalculator";

/// The server log records of this test binary: `(level, class, method, message)`.
static RECORDS: Mutex<Vec<(Level, String, String, String)>> = Mutex::new(Vec::new());

fn capture(level: Level, class: &str, method: &str, message: &str, _cause: Option<&str>) {
    RECORDS.lock().unwrap().push((
        level,
        class.to_owned(),
        method.to_owned(),
        message.to_owned(),
    ));
}

/// The calculator's records whose message mentions `rule_label` (other tests of this binary
/// may log at the same time).
fn calculator_records(rule_label: &str) -> Vec<(Level, String)> {
    RECORDS
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, class, method, message)| {
            class == CALCULATOR_CLASS && method == "compute" && message.contains(rule_label)
        })
        .map(|(level, _, _, message)| (*level, message.clone()))
        .collect()
}

/// A mock rule with a configurable `string_list_attr` and a `$computed` string attribute whose
/// computed default declares no dependencies and runs `get_default`.
fn rule_with_undeclared_dependency(
    name: &'static str,
    get_default: fn(&dyn AttributeMap) -> Option<AttrValue>,
) -> MockRule {
    MockRule::new(move || {
        MockRule::define(
            name,
            vec![
                attribute("string_list_attr", Type::StringList, |_| {}),
                attribute("$computed", Type::String, |a| {
                    a.value_computed_default(Arc::new(ComputedDefault::new_native(
                        Vec::new(),
                        "blaze_only.SyntheticAttributeHashRecoveryTest$ComputedDefault",
                        Arc::new(get_default),
                    )));
                }),
            ],
        )
    })
}

static READ_CONFIGURABLE: AtomicBool = AtomicBool::new(false);
static READ_MISSING: AtomicBool = AtomicBool::new(false);
static THROW_ILLEGAL_STATE: AtomicBool = AtomicBool::new(false);

/// Once switched on, reads the configurable `string_list_attr` through the raw mapper: the
/// mapper's "Unexpected configurable attribute" (AbstractAttributeMapper.java:69).
fn read_configurable_attribute(rule: &dyn AttributeMap) -> Option<AttrValue> {
    if READ_CONFIGURABLE.load(Ordering::SeqCst) {
        rule.get("string_list_attr", Type::StringList);
    }
    Some(AttrValue::String("loaded".to_owned()))
}

/// Once switched on, reads an attribute the rule class does not have: "No such attribute"
/// (RuleOrMacroInstance.java:239 getAttr).
fn read_missing_attribute(rule: &dyn AttributeMap) -> Option<AttrValue> {
    if READ_MISSING.load(Ordering::SeqCst) {
        rule.get("no_such_attr", Type::String);
    }
    Some(AttrValue::String("loaded".to_owned()))
}

/// Once switched on, throws an exception that is not an `IllegalArgumentException`.
fn throw_illegal_state(_rule: &dyn AttributeMap) -> Option<AttrValue> {
    if THROW_ILLEGAL_STATE.load(Ordering::SeqCst) {
        panic!("IllegalStateException: not an IllegalArgumentException");
    }
    Some(AttrValue::String("loaded".to_owned()))
}

/// The test case with the three mock rules and `<package>/BUILD` holding `build_lines`.
fn set_up(package: &str, build_lines: &[&str]) -> BuildViewTestCase {
    blaze_util::server_logger::set_sink(capture);
    let mut builder = ConfiguredRuleClassProviderBuilder::new();
    builder.add_rule_definition(rule_with_undeclared_dependency(
        "rule_reading_configurable_attr",
        read_configurable_attribute,
    ));
    builder.add_rule_definition(rule_with_undeclared_dependency(
        "rule_reading_missing_attr",
        read_missing_attribute,
    ));
    builder.add_rule_definition(rule_with_undeclared_dependency(
        "rule_throwing_illegal_state",
        throw_illegal_state,
    ));
    TestRuleClassProvider::add_standard_rules(&mut builder);
    let mut t = BuildViewTestCase::new();
    t.use_rule_class_provider(builder.build());
    t.scratch.file(&format!("{package}/BUILD"), build_lines);
    t
}

fn get_rule(t: &mut BuildViewTestCase, label: &str) -> Arc<Rule> {
    t.get_target(label)
        .unwrap_or_else(|_| panic!("{label}"))
        .as_rule()
        .unwrap_or_else(|| panic!("{label} is not a rule"))
        .clone()
}

fn compute(rule: &Rule) -> String {
    SyntheticAttributeHashCalculator::compute(
        rule,
        &HashMap::new(),
        "",
        DigestHashFunction::Sha256,
        /* include_attribute_source_aspects= */ false,
        /* include_starlark_rule_env= */ false,
    )
}

#[test]
fn blaze_only_computed_default_reading_configurable_attribute_is_skipped() {
    let mut t = set_up(
        "configurable",
        &[
            "config_setting(name = 'opt', values = {'compilation_mode': 'opt'})",
            // A select with a real condition: one with only the default branch is simplified to
            // its value when the package loads (BuildType.java:152, simplifyUnconditionalSelects).
            "rule_reading_configurable_attr(",
            "    name = 'configurable',",
            "    string_list_attr = select({':opt': ['a'], '//conditions:default': ['b']}),",
            ")",
        ],
    );
    let rule = get_rule(&mut t, "//configurable:configurable");
    READ_CONFIGURABLE.store(true, Ordering::SeqCst);
    compute(&rule);
    let records = calculator_records("//configurable:configurable");
    assert_eq!(records.len(), 1, "{records:?}");
    let (level, message) = &records[0];
    assert_eq!(*level, Level::Warning);
    // The text ends with the select's `Starlark.repr` (AbstractAttributeMapper.java:69), which
    // this test does not spell out.
    assert!(
        message.starts_with(
            "Recovering from failed evaluation of ComputedDefault attribute value: \
             java.lang.IllegalArgumentException: Unexpected configurable attribute \
             \"string_list_attr\" in rule_reading_configurable_attr rule //configurable:configurable: \
             expected list(string), is select("
        ),
        "{message}"
    );
}

#[test]
fn blaze_only_computed_default_reading_missing_attribute_is_skipped() {
    let mut t = set_up("missing", &["rule_reading_missing_attr(name = 'missing')"]);
    let rule = get_rule(&mut t, "//missing:missing");
    READ_MISSING.store(true, Ordering::SeqCst);
    compute(&rule);
    assert_eq!(
        calculator_records("//missing:missing"),
        vec![(
            Level::Warning,
            "Recovering from failed evaluation of ComputedDefault attribute value: \
             java.lang.IllegalArgumentException: No such attribute no_such_attr in \
             rule_reading_missing_attr rule //missing:missing"
                .to_owned()
        )]
    );
}

#[test]
fn blaze_only_computed_default_other_exception_is_rethrown() {
    let mut t = set_up(
        "illegal_state",
        &["rule_throwing_illegal_state(name = 'illegal_state')"],
    );
    let rule = get_rule(&mut t, "//illegal_state:illegal_state");
    THROW_ILLEGAL_STATE.store(true, Ordering::SeqCst);
    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| compute(&rule)))
        .expect_err("a panic that is not an IllegalArgumentException passes through");
    let message = payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned());
    assert_eq!(
        message.as_deref(),
        Some("IllegalStateException: not an IllegalArgumentException")
    );
    assert_eq!(calculator_records("//illegal_state:illegal_state"), vec![]);
}
