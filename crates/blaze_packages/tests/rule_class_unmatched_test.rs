//! The 17 `RuleClassTest` methods the in-crate port (`src/rule_class/tests.rs`) does not have:
//! duplicated labels in selects and in label-list dicts, implicit outputs with
//! basename/dirname and with an unsupported attribute type, computed-default declarations, and
//! placeholder substitution. Their fixture (`createDummyPackageBuilder`, `createRule`,
//! `getRuleClassWithComputedDefault`) is rebuilt here from the public API, as the in-crate
//! one is private to that module; `newRuleClass` is `new_rule_class_for_test` (the "testing"
//! feature).
//!
//! Java passes the attribute values as Java objects (lists, maps, `SelectorList`s); here they
//! are the Starlark values a BUILD file gives (`list`, `dict`, `select`).

use std::sync::Arc;

use blaze_events::{Event, EventKind};
use blaze_packages::attribute::raw_attribute_mapper::RawAttributeMapper;
use blaze_packages::attribute::{
    Attribute, AttributeMap, ComputedDefault, ImplicitOutputsFunction, attr,
};
use blaze_packages::package::rule_factory::BuildLangTypedAttributeValuesMap;
use blaze_packages::package::{Package, PackageLimits, PackageSettings, TargetDefinitionContext};
use blaze_packages::rule_class::RuleClass;
use blaze_packages::rule_class::rule_class::new_rule_class_for_test;
use blaze_packages::target::Rule;
use blaze_packages::types::{AttrValue, SelectorList, SelectorValue, Type};
use indexmap::IndexMap;
use starlark::values::dict::AllocDict;
use starlark::values::list::AllocList;
use starlark::values::{Heap, Value};

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:86 RuleClassTest.DUMMY_CONFIGURED_TARGET_FACTORY
const DUMMY_CONFIGURED_TARGET_FACTORY: &str = "DummyConfiguredTargetFactory";
// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:260 RuleClassTest.TEST_PACKAGE_NAME
const TEST_PACKAGE_NAME: &str = "testpackage";
// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:264 RuleClassTest.TEST_RULE_DEFINED_AT_LINE
const TEST_RULE_DEFINED_AT_LINE: usize = 42;
/// `root.getRelative("testpackage/BUILD")` (PackageLoadingTestCase's root is `/workspace`;
/// RuleClassTest.java:272 `setRuleLocation`).
const TEST_BUILDFILE_PATH: &str = "/workspace/testpackage/BUILD";

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:278 RuleClassTest.createDummyPackageBuilder
fn create_dummy_package_builder() -> TargetDefinitionContext {
    let fs =
        blaze_vfs::unix_file_system::UnixFileSystem::create(blaze_vfs::DigestHashFunction::Sha256);
    let root = blaze_vfs::Root::from_path(blaze_vfs::Path::create_from_str("/workspace", &fs));
    let build_file = blaze_vfs::RootedPath::to_rooted_path(
        root,
        &blaze_vfs::PathFragment::create(&format!("{TEST_PACKAGE_NAME}/BUILD")),
    );
    Package::new_package_builder(
        PackageSettings::default(),
        blaze_cmdline::PackageIdentifier::create_in_main_repo_str(TEST_PACKAGE_NAME),
        build_file,
        "_main".to_owned(),
        None,
        None,
        /* no_implicit_file_export= */ false,
        /* simplify_unconditional_selects_in_rule_attrs= */ true,
        blaze_cmdline::repository_mapping::EMPTY.clone(),
        blaze_cmdline::repository_mapping::EMPTY.clone(),
        blaze_packages::package::package_overhead_estimator::NOOP_ESTIMATOR.clone(),
        None,
        None,
        None,
        /* enable_name_conflict_checking= */ true,
        /* track_full_macro_information= */ true,
        PackageLimits::default(),
    )
}

/// `createRule(ruleClass, name, attributeValues)`: the rule and the events the reporter's
/// collector keeps (`EventKind.ERRORS_WARNINGS_AND_INFO`, FoundationTestCase.java:103). The
/// attribute `name` is added as `my-name` unless given (`ensureNameAttrValuePresent`,
/// RuleClassTest.java:151).
// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:1250 RuleClassTest.createRule
fn create_rule(
    rule_class: &Arc<RuleClass>,
    name: &str,
    values: impl for<'v> FnOnce(Heap<'v>) -> Vec<(&'static str, Value<'v>)>,
) -> (Rule, Vec<Event>) {
    let pkg_builder = create_dummy_package_builder();
    let rule_label = pkg_builder
        .create_label(name)
        .unwrap_or_else(|e| panic!("IllegalArgumentException: Rule has illegal label: {e:?}"));
    let rule = starlark::environment::Module::with_temp_heap(|module| {
        let heap = module.heap();
        let mut attribute_values: IndexMap<String, Value> = values(heap)
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect();
        if !attribute_values.contains_key("name") {
            attribute_values.insert("name".to_owned(), heap.alloc_str("my-name").to_value());
        }
        rule_class
            .create_rule(
                &pkg_builder,
                rule_label,
                &BuildLangTypedAttributeValuesMap::new(attribute_values),
                true,
                &[blaze_starlark::error::StackEntry {
                    name: "<toplevel>".to_owned(),
                    location: Some(blaze_starlark::Location {
                        file: TEST_BUILDFILE_PATH.to_owned(),
                        line: TEST_RULE_DEFINED_AT_LINE,
                        column: 0,
                    }),
                    source_line: None,
                }],
            )
            .unwrap_or_else(|e| panic!("{e}"))
    });
    // pkgBuilder.getLocalEventHandler().replayOn(reporter).
    let events = pkg_builder
        .get_local_event_handler()
        .get_events()
        .into_iter()
        .filter(|e| EventKind::ERRORS_WARNINGS_AND_INFO.contains(e.get_kind()))
        .collect();
    (rule, events)
}

/// `createRule` with the reporter's `failFastHandler` still installed: an error event fails
/// the test (FoundationTestCase.java:62-66).
fn create_rule_fail_fast(
    rule_class: &Arc<RuleClass>,
    name: &str,
    values: impl for<'v> FnOnce(Heap<'v>) -> Vec<(&'static str, Value<'v>)>,
) -> Rule {
    let (rule, events) = create_rule(rule_class, name, values);
    let errors: Vec<&Event> = events
        .iter()
        .filter(|e| EventKind::ERRORS.contains(e.get_kind()))
        .collect();
    assert!(errors.is_empty(), "failFastHandler: {errors:?}");
    rule
}

/// `MoreAsserts.assertContainsEvent(eventCollector, expected)`: an event whose `toString()`
/// contains `expected`.
// Java: src/test/java/com/google/devtools/build/lib/testutil/MoreAsserts.java:286 MoreAsserts.assertContainsEvent
fn assert_contains_event(events: &[Event], expected_event: &str) {
    assert!(
        events
            .iter()
            .any(|event| event.to_string().contains(expected_event)),
        "Event '{expected_event}' not found; found these though: {events:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:329 RuleClassTest.assertDupError
fn assert_dup_error(events: &[Event], label: &str, attr_name: &str, rule_name: &str) {
    assert_contains_event(
        events,
        &format!(
            "Label '{label}' is duplicated in the '{attr_name}' attribute of rule '{rule_name}'"
        ),
    );
}

/// The `ruleDeps` class of the duplicated-deps tests: one mandatory attribute of `type_`.
fn deps_rule_class(attr_name: &str, type_: Type) -> Arc<RuleClass> {
    Arc::new(new_rule_class_for_test(
        "ruleDeps",
        false,
        false,
        false,
        false,
        false,
        ImplicitOutputsFunction::None,
        DUMMY_CONFIGURED_TARGET_FACTORY,
        true,
        vec![
            attr(attr_name, type_)
                .mandatory()
                .legacy_allow_any_file_type()
                .build(),
        ],
    ))
}

fn list<'v>(heap: Heap<'v>, items: &[&str]) -> Value<'v> {
    heap.alloc(AllocList(items.iter().copied()))
}

fn dict<'v>(heap: Heap<'v>, entries: Vec<(&str, Value<'v>)>) -> Value<'v> {
    heap.alloc(AllocDict(entries))
}

/// `SelectorList.of(new SelectorValue(ImmutableMap.of(conditions...), ""))`.
fn select<'v>(heap: Heap<'v>, conditions: Vec<(&str, Value<'v>)>) -> Value<'v> {
    let dictionary = conditions
        .into_iter()
        .map(|(k, v)| (heap.alloc_str(k).to_value(), v))
        .collect();
    let selector = heap.alloc(SelectorValue::new(dictionary, String::new()));
    heap.alloc(SelectorList::of_selector(selector))
}

/// `SelectorList.concat(a, b)`.
fn concat<'v>(heap: Heap<'v>, a: Value<'v>, b: Value<'v>) -> Value<'v> {
    heap.alloc(SelectorList::concat(a, b).expect("SelectorList.concat"))
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:335 RuleClassTest.testDuplicatedDepsWithinSingleSelectConditionError
#[test]
fn test_duplicated_deps_within_single_select_condition_error() {
    let deps_rule_class = deps_rule_class("list1", Type::LabelList);

    // expect errors
    let (_, events) = create_rule(&deps_rule_class, "depsRule", |heap| {
        let selector_list1 = select(
            heap,
            vec![("//conditions:a", list(heap, &[":dup1", ":dup1"]))],
        );
        vec![("list1", selector_list1)]
    });

    assert_eq!(events.len(), 1, "{events:?}");
    assert_dup_error(&events, "//testpackage:dup1", "list1", "depsRule");
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:370 RuleClassTest.testDuplicatedDepsWithinConditionMultipleSelectsErrors
#[test]
fn test_duplicated_deps_within_condition_multiple_selects_errors() {
    let deps_rule_class = deps_rule_class("list1", Type::LabelList);

    // expect errors
    let (_, events) = create_rule(&deps_rule_class, "depsRule", |heap| {
        let selector_list1a = select(
            heap,
            vec![
                ("//conditions:a", list(heap, &[":dup1", "dup1"])),
                ("//conditions:b", list(heap, &[":nodup1"])),
            ],
        );
        let selector_list1b = select(
            heap,
            vec![
                ("//conditions:c", list(heap, &[":dup2", "dup2"])),
                ("//conditions:d", list(heap, &[":nodup1"])),
            ],
        );
        vec![("list1", concat(heap, selector_list1a, selector_list1b))]
    });

    assert_eq!(events.len(), 2, "{events:?}");
    assert_dup_error(&events, "//testpackage:dup1", "list1", "depsRule");
    assert_dup_error(&events, "//testpackage:dup2", "list1", "depsRule");
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:417 RuleClassTest.testSameDepAcrossMultipleSelectsNoDuplicateNoError
#[test]
fn test_same_dep_across_multiple_selects_no_duplicate_no_error() {
    let deps_rule_class = deps_rule_class("list1", Type::LabelList);

    // ignore duplicates across selects where values appear duplicated but are not
    create_rule_fail_fast(&deps_rule_class, "depsRule", |heap| {
        let selector_list1a = select(
            heap,
            vec![
                ("//conditions:a", list(heap, &[":nodup1"])),
                ("//conditions:b", list(heap, &[":nodup2"])),
            ],
        );
        let selector_list1b = select(
            heap,
            vec![
                ("//conditions:a", list(heap, &[":nodup2"])),
                ("//conditions:b", list(heap, &[":nodup1"])),
            ],
        );
        vec![("list1", concat(heap, selector_list1a, selector_list1b))]
    });
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:458 RuleClassTest.testSameDepAcrossMultipleSelectsIsDuplicateNoError
#[test]
fn test_same_dep_across_multiple_selects_is_duplicate_no_error() {
    let deps_rule_class = deps_rule_class("list1", Type::LabelList);

    // repetition of dup1 is identified at analysis time, not loading time
    create_rule_fail_fast(&deps_rule_class, "depsRule", |heap| {
        let selector_list1a = select(
            heap,
            vec![
                ("//conditions:a", list(heap, &[":dup1"])),
                ("//conditions:b", list(heap, &[":nodup1"])),
            ],
        );
        let selector_list1b = select(
            heap,
            vec![
                ("//conditions:a", list(heap, &[":dup1"])),
                ("//conditions:b", list(heap, &[":nodup2"])),
            ],
        );
        vec![("list1", concat(heap, selector_list1a, selector_list1b))]
    });
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:499 RuleClassTest.testSameDepAcrossConditionsInSelectNoError
#[test]
fn test_same_dep_across_conditions_in_select_no_error() {
    let deps_rule_class = deps_rule_class("list1", Type::LabelList);

    create_rule_fail_fast(&deps_rule_class, "depsRule", |heap| {
        let selector_list1 = select(
            heap,
            vec![
                ("//conditions:a", list(heap, &[":nodup1"])),
                ("//conditions:b", list(heap, &[":nodup1"])),
            ],
        );
        vec![("list1", selector_list1)]
    });
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:532 RuleClassTest.testDuplicatedDepsInLabelListDict
#[test]
fn test_duplicated_deps_in_label_list_dict() {
    let deps_rule_class = Arc::new(new_rule_class_for_test(
        "ruleDeps",
        false,
        false,
        false,
        false,
        false,
        ImplicitOutputsFunction::None,
        DUMMY_CONFIGURED_TARGET_FACTORY,
        true,
        vec![
            attr("dict1", Type::LabelListDict)
                .mandatory()
                .legacy_allow_any_file_type()
                .build(),
            attr("dict2", Type::LabelListDict)
                .mandatory()
                .legacy_allow_any_file_type()
                .build(),
            attr("dict3", Type::LabelListDict)
                .mandatory()
                .legacy_allow_any_file_type()
                .build(),
        ],
    ));

    // LinkedHashMap -> predictable iteration order for testing
    let (_, events) = create_rule(&deps_rule_class, "depsRule", |heap| {
        vec![
            // Duplicates within a key's list should error
            (
                "dict1",
                dict(
                    heap,
                    vec![
                        (
                            "key1",
                            list(heap, &["//testpackage:dup1", ":dup1", ":nodup"]),
                        ),
                        ("key2", list(heap, &[":nodup1"])),
                    ],
                ),
            ),
            // No duplicates - should pass
            (
                "dict2",
                dict(heap, vec![("key1", list(heap, &[":nodup1", ":nodup2"]))]),
            ),
            // Duplicates within key3's list
            (
                "dict3",
                dict(
                    heap,
                    vec![
                        ("key3", list(heap, &[":dup1", ":dup1", ":dup2", ":dup2"])),
                        ("key4", list(heap, &[":nodup3"])),
                    ],
                ),
            ),
        ]
    });

    assert_eq!(events.len(), 3, "{events:?}");
    assert_dup_error(&events, "//testpackage:dup1", "dict1", "depsRule");
    assert_dup_error(&events, "//testpackage:dup1", "dict3", "depsRule");
    assert_dup_error(&events, "//testpackage:dup2", "dict3", "depsRule");
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:579 RuleClassTest.testDuplicatedDepsInLabelListDictWithinSingleSelectConditionError
#[test]
fn test_duplicated_deps_in_label_list_dict_within_single_select_condition_error() {
    let deps_rule_class = deps_rule_class("dict1", Type::LabelListDict);

    // expect errors
    let (_, events) = create_rule(&deps_rule_class, "depsRule", |heap| {
        let selector_list1 = select(
            heap,
            vec![(
                "//conditions:a",
                dict(heap, vec![("key1", list(heap, &[":dup1", ":dup1"]))]),
            )],
        );
        vec![("dict1", selector_list1)]
    });

    assert_eq!(events.len(), 1, "{events:?}");
    assert_dup_error(&events, "//testpackage:dup1", "dict1", "depsRule");
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:616 RuleClassTest.testDuplicatedDepsInLabelListDictWithinConditionMultipleSelectsErrors
#[test]
fn test_duplicated_deps_in_label_list_dict_within_condition_multiple_selects_errors() {
    let deps_rule_class = deps_rule_class("dict1", Type::LabelListDict);

    // expect errors
    let (_, events) = create_rule(&deps_rule_class, "depsRule", |heap| {
        let selector_list1a = select(
            heap,
            vec![
                (
                    "//conditions:a",
                    dict(heap, vec![("key1", list(heap, &[":dup1", "dup1"]))]),
                ),
                (
                    "//conditions:b",
                    dict(heap, vec![("key1", list(heap, &[":nodup1"]))]),
                ),
            ],
        );
        let selector_list1b = select(
            heap,
            vec![
                (
                    "//conditions:c",
                    dict(heap, vec![("key2", list(heap, &[":dup2", "dup2"]))]),
                ),
                (
                    "//conditions:d",
                    dict(heap, vec![("key2", list(heap, &[":nodup1"]))]),
                ),
            ],
        );
        vec![("dict1", concat(heap, selector_list1a, selector_list1b))]
    });

    assert_eq!(events.len(), 2, "{events:?}");
    assert_dup_error(&events, "//testpackage:dup1", "dict1", "depsRule");
    assert_dup_error(&events, "//testpackage:dup2", "dict1", "depsRule");
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:668 RuleClassTest.testSameDepInLabelListDictAcrossMultipleSelectsNoDuplicateNoError
#[test]
fn test_same_dep_in_label_list_dict_across_multiple_selects_no_duplicate_no_error() {
    let deps_rule_class = deps_rule_class("dict1", Type::LabelListDict);

    // ignore duplicates across selects where values appear duplicated but are not
    create_rule_fail_fast(&deps_rule_class, "depsRule", |heap| {
        let selector_list1a = select(
            heap,
            vec![
                (
                    "//conditions:a",
                    dict(heap, vec![("key1", list(heap, &[":nodup1"]))]),
                ),
                (
                    "//conditions:b",
                    dict(heap, vec![("key1", list(heap, &[":nodup2"]))]),
                ),
            ],
        );
        let selector_list1b = select(
            heap,
            vec![
                (
                    "//conditions:a",
                    dict(heap, vec![("key1", list(heap, &[":nodup2"]))]),
                ),
                (
                    "//conditions:b",
                    dict(heap, vec![("key1", list(heap, &[":nodup1"]))]),
                ),
            ],
        );
        vec![("dict1", concat(heap, selector_list1a, selector_list1b))]
    });
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:713 RuleClassTest.testSameDepInLabelListDictAcrossMultipleSelectsIsDuplicateNoError
#[test]
fn test_same_dep_in_label_list_dict_across_multiple_selects_is_duplicate_no_error() {
    let deps_rule_class = deps_rule_class("dict1", Type::LabelListDict);

    // repetition of dup1 is identified at analysis time, not loading time
    create_rule_fail_fast(&deps_rule_class, "depsRule", |heap| {
        let selector_list1a = select(
            heap,
            vec![
                (
                    "//conditions:a",
                    dict(heap, vec![("key1", list(heap, &[":dup1"]))]),
                ),
                (
                    "//conditions:b",
                    dict(heap, vec![("key1", list(heap, &[":nodup1"]))]),
                ),
            ],
        );
        let selector_list1b = select(
            heap,
            vec![
                (
                    "//conditions:a",
                    dict(heap, vec![("key1", list(heap, &[":dup1"]))]),
                ),
                (
                    "//conditions:b",
                    dict(heap, vec![("key1", list(heap, &[":nodup2"]))]),
                ),
            ],
        );
        vec![("dict1", concat(heap, selector_list1a, selector_list1b))]
    });
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:758 RuleClassTest.testSameDepInLabelListDictAcrossConditionsInSelectNoError
#[test]
fn test_same_dep_in_label_list_dict_across_conditions_in_select_no_error() {
    let deps_rule_class = deps_rule_class("dict1", Type::LabelListDict);

    create_rule_fail_fast(&deps_rule_class, "depsRule", |heap| {
        let selector_list1 = select(
            heap,
            vec![
                (
                    "//conditions:a",
                    dict(heap, vec![("key1", list(heap, &[":nodup1"]))]),
                ),
                (
                    "//conditions:b",
                    dict(heap, vec![("key1", list(heap, &[":nodup1"]))]),
                ),
            ],
        );
        vec![("dict1", selector_list1)]
    });
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:793 RuleClassTest.testDuplicatedDepsInLabelListDictAcrossKeysNoError
#[test]
fn test_duplicated_deps_in_label_list_dict_across_keys_no_error() {
    let deps_rule_class = deps_rule_class("dict1", Type::LabelListDict);

    // Same label appearing in different keys is allowed
    create_rule_fail_fast(&deps_rule_class, "depsRule", |heap| {
        vec![(
            "dict1",
            dict(
                heap,
                vec![
                    ("key1", list(heap, &[":dep1", ":dep2"])),
                    ("key2", list(heap, &[":dep1", ":dep3"])),
                ],
            ),
        )]
    });
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:921 RuleClassTest.testImplicitOutsWithBasenameDirname
#[test]
fn test_implicit_outs_with_basename_dirname() {
    let rule_class = Arc::new(new_rule_class_for_test(
        "ruleClass",
        false,
        false,
        false,
        false,
        false,
        ImplicitOutputsFunction::from_templates(&["%{dirname}lib%{basename}.bar"]),
        DUMMY_CONFIGURED_TARGET_FACTORY,
        true,
        vec![],
    ));

    let rule = Arc::new(create_rule_fail_fast(&rule_class, "myRule", |_| vec![]));
    let outputs = rule.get_output_files();
    assert_eq!(outputs.len(), 1, "getOnlyElement");
    assert_eq!(outputs[0].get_name(), "libmyRule.bar");

    let rule_with_slash = Arc::new(create_rule_fail_fast(
        &rule_class,
        "myRule/with/slash",
        |_| vec![],
    ));
    let outputs = rule_with_slash.get_output_files();
    assert_eq!(outputs.len(), 1, "getOnlyElement");
    assert_eq!(outputs[0].get_name(), "myRule/with/libslash.bar");
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:948 RuleClassTest.implicitOutputs_usingUnsupportedAttributeType_failsCleanly
#[test]
fn implicit_outputs_using_unsupported_attribute_type_fails_cleanly() {
    let rule_class = Arc::new(new_rule_class_for_test(
        "ruleClass",
        false,
        false,
        false,
        false,
        false,
        ImplicitOutputsFunction::from_templates(&["%{truthiness}"]),
        DUMMY_CONFIGURED_TARGET_FACTORY,
        true,
        vec![attr("truthiness", Type::Boolean).build()],
    ));

    let (my_rule, events) = create_rule(&rule_class, "myrule", |heap| {
        vec![
            ("truthiness", Value::new_bool(true)),
            ("name", heap.alloc_str("myrule").to_value()),
        ]
    });
    assert!(my_rule.contains_errors());
    assert_contains_event(
        &events,
        "In rule //testpackage:myrule: For attribute 'truthiness' in outputs: Attributes of type \
         boolean cannot be used in an outputs substitution template",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:982 RuleClassTest.getRuleClassWithComputedDefault
fn get_rule_class_with_computed_default(computed_default: Attribute) -> Arc<RuleClass> {
    Arc::new(new_rule_class_for_test(
        "ruleClass",
        false,
        false,
        false,
        false,
        false,
        ImplicitOutputsFunction::from_templates(&["empty"]),
        DUMMY_CONFIGURED_TARGET_FACTORY,
        true,
        vec![
            attr("condition", Type::Boolean)
                .value(Some(AttrValue::Bool(false)))
                .build(),
            attr("declared1", Type::Boolean)
                .value(Some(AttrValue::Bool(false)))
                .build(),
            attr("declared2", Type::Boolean)
                .value(Some(AttrValue::Bool(false)))
                .build(),
            attr("nonconfigurable", Type::Boolean)
                .nonconfigurable("test")
                .value(Some(AttrValue::Bool(false)))
                .build(),
            computed_default,
        ],
    ))
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:1007 RuleClassTest.checkValidComputedDefault
fn check_valid_computed_default(expected_value: AttrValue, computed_default: &Attribute) {
    assert!(
        matches!(
            computed_default.get_default_value_unchecked(),
            Some(AttrValue::ComputedDefault(_))
        ),
        "{:?}",
        computed_default.get_default_value_unchecked()
    );
    // The callers' attrValueMap is ImmutableMap.of().
    let rule = create_rule_fail_fast(
        &get_rule_class_with_computed_default(computed_default.clone()),
        "myRule",
        |_| vec![],
    );
    let attributes = RawAttributeMapper::of(&rule);
    assert_eq!(
        attributes.get(computed_default.get_name(), computed_default.get_type()),
        Some(expected_value)
    );
}

/// The IllegalArgumentException is a panic whose text is the class name, ": " and the message.
// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:1022 RuleClassTest.checkInvalidComputedDefault
fn check_invalid_computed_default(computed_default: &Attribute, expected_message: &str) {
    let rule_class = get_rule_class_with_computed_default(computed_default.clone());
    let e = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        create_rule(&rule_class, "myRule", |_| vec![])
    }))
    .err()
    .expect("expected an IllegalArgumentException");
    let message = e
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| e.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .unwrap_or_default();
    assert_eq!(
        message,
        format!("IllegalArgumentException: {expected_message}")
    );
}

/// A boolean attribute whose default is a native computed default: the anonymous
/// `Attribute.ComputedDefault` subclass `java_class_name` (javac numbers RuleClassTest's
/// anonymous classes in source order: $1 is testComputedDefault's at :1038, $2 to $7 are
/// testComputedDefaultDeclarations' at :1062-:1119, $8 is at :1137).
fn computed_default_attr(
    name: &str,
    dependencies: &[&str],
    java_class_name: &'static str,
    f: impl Fn(&dyn AttributeMap) -> Option<AttrValue> + Send + Sync + 'static,
) -> Attribute {
    let mut builder = attr(name, Type::Boolean);
    builder.value_computed_default(Arc::new(ComputedDefault::new_native(
        dependencies.iter().map(|d| (*d).to_owned()).collect(),
        java_class_name,
        Arc::new(f),
    )));
    builder.build()
}

fn get_bool(rule: &dyn AttributeMap, name: &str) -> bool {
    match rule.get(name, Type::Boolean) {
        Some(AttrValue::Bool(b)) => b,
        other => panic!("{name}: {other:?}"),
    }
}

/// Tests that computed defaults can only read attribute values for configurable attributes that
/// have been explicitly declared.
// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:1057 RuleClassTest.testComputedDefaultDeclarations
#[test]
fn test_computed_default_declarations() {
    check_valid_computed_default(
        AttrValue::Bool(false),
        &computed_default_attr(
            "$good_default_no_declares",
            &[],
            "com.google.devtools.build.lib.packages.RuleClassTest$2",
            // OK: not a value check:
            |rule| {
                Some(AttrValue::Bool(
                    rule.is_attribute_value_explicitly_specified("undeclared"),
                ))
            },
        ),
    );

    check_valid_computed_default(
        AttrValue::Bool(false),
        &computed_default_attr(
            "$good_default_one_declare",
            &["declared1"],
            "com.google.devtools.build.lib.packages.RuleClassTest$3",
            |rule| rule.get("declared1", Type::Boolean),
        ),
    );

    check_valid_computed_default(
        AttrValue::Bool(false),
        &computed_default_attr(
            "$good_default_two_declares",
            &["declared1", "declared2"],
            "com.google.devtools.build.lib.packages.RuleClassTest$4",
            |rule| {
                Some(AttrValue::Bool(
                    get_bool(rule, "declared1") && get_bool(rule, "declared2"),
                ))
            },
        ),
    );

    check_invalid_computed_default(
        &computed_default_attr(
            "$bad_default_no_declares",
            &[],
            "com.google.devtools.build.lib.packages.RuleClassTest$5",
            |rule| rule.get("declared1", Type::Boolean),
        ),
        "attribute \"declared1\" isn't available in this computed default context",
    );

    check_invalid_computed_default(
        &computed_default_attr(
            "$bad_default_one_declare",
            &["declared1"],
            "com.google.devtools.build.lib.packages.RuleClassTest$6",
            |rule| {
                Some(AttrValue::Bool(
                    get_bool(rule, "declared1") || get_bool(rule, "declared2"),
                ))
            },
        ),
        "attribute \"declared2\" isn't available in this computed default context",
    );

    check_invalid_computed_default(
        &computed_default_attr(
            "$bad_default_two_declares",
            &["declared1", "declared2"],
            "com.google.devtools.build.lib.packages.RuleClassTest$7",
            |rule| rule.get("condition", Type::Boolean),
        ),
        "attribute \"condition\" isn't available in this computed default context",
    );
}

/// Tests that computed defaults *can* read attribute values for non-configurable attributes
/// without needing to explicitly declare them.
// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:1132 RuleClassTest.testComputedDefaultWithNonConfigurableAttributes
#[test]
fn test_computed_default_with_non_configurable_attributes() {
    check_valid_computed_default(
        AttrValue::Bool(false),
        &computed_default_attr(
            "$good_default_reading_undeclared_nonconfigurable_attribute",
            &[],
            "com.google.devtools.build.lib.packages.RuleClassTest$8",
            |rule| rule.get("nonconfigurable", Type::Boolean),
        ),
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:1184 RuleClassTest.testSubstitutePlaceholderIntoTemplate
#[test]
fn test_substitute_placeholder_into_template() {
    let rule_class = Arc::new(new_rule_class_for_test(
        "ruleA",
        false,
        false,
        false,
        false,
        false,
        ImplicitOutputsFunction::None,
        DUMMY_CONFIGURED_TARGET_FACTORY,
        true,
        vec![
            attr("a", Type::StringList).mandatory().build(),
            attr("b", Type::StringList).mandatory().build(),
            attr("c", Type::StringList).mandatory().build(),
            attr("baz", Type::StringList).mandatory().build(),
            attr("empty", Type::StringList).build(),
        ],
    ));

    let rule = create_rule_fail_fast(&rule_class, "testrule", |heap| {
        vec![
            ("a", list(heap, &["a", "A"])),
            ("b", list(heap, &["b", "B"])),
            ("c", list(heap, &["c", "C"])),
            ("baz", list(heap, &["baz", "BAZ"])),
            ("empty", list(heap, &[])),
        ]
    });
    let rule = RawAttributeMapper::of(&rule);
    let substitute = |template: &str| -> Vec<String> {
        ImplicitOutputsFunction::substitute_placeholder_into_template(template, &rule)
            .unwrap_or_else(|e| panic!("{e}"))
    };

    assert_eq!(substitute("foo"), ["foo"]);
    assert_eq!(substitute("foo-%{baz}-bar"), ["foo-baz-bar", "foo-BAZ-bar"]);
    assert_eq!(
        substitute("%{a}-%{b}-%{c}"),
        [
            "a-b-c", "a-b-C", "a-B-c", "a-B-C", "A-b-c", "A-b-C", "A-B-c", "A-B-C"
        ]
    );
    assert_eq!(substitute("%{a"), ["%{a"]);
    assert_eq!(substitute("%{a}}"), ["a}", "A}"]);
    assert!(substitute("x%{a}y%{empty}").is_empty());
}
