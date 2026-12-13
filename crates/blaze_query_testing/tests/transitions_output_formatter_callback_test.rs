//! Java's `TransitionsOutputFormatterTest`
//! (src/test/java/com/google/devtools/build/lib/query2/cquery/TransitionsOutputFormatterTest.java),
//! a `ConfiguredTargetQueryTest`. The inherited `AbstractQueryTest` and `PostAnalysisQueryTest`
//! tests run in `configured_target_query_semantics_test.rs`.

mod common;

use std::sync::Arc;

use blaze_analysis::config::transitions::{ConfigurationTransition, NativeTestTransitionFactory};
use blaze_cquery::cquery::cquery_threadsafe_callback::CqueryThreadsafeCallback;
use blaze_cquery::cquery::transitions_output_formatter_callback::TransitionsOutputFormatterCallback;
use blaze_events::StoredEventHandler;
use blaze_optdefs::command::cquery_options::{CqueryOptions, Transitions};
use blaze_packages::target::LabelPrinter;
use blaze_packages::types::{FileTypeSet, Type};
use blaze_query_engine::Setting;
use blaze_query_testing::{EnvironmentKind, collect_target_patterns_with_default_functions};
use blaze_sky_top::testing::test_rule_class_provider::{MockRule, attribute};
use common::post_analysis_query_tests::{
    FooPatchTransition, foo_patch_attr_transition_factory, foo_patch_rule_transition_factory,
    foo_split_transition_factory,
};
use common::{AbstractQueryTest, Suite};

/// The fixture after `setUpCqueryOptions` (`@Before`): the test, `options = new
/// CqueryOptions()` and the reporter's events (`new Reporter(new EventBus(), events::add)`).
// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/TransitionsOutputFormatterTest.java:56 TransitionsOutputFormatterTest.setUpCqueryOptions
fn set_up() -> (AbstractQueryTest, CqueryOptions, Arc<StoredEventHandler>) {
    let mut t = AbstractQueryTest::new(Suite::Cquery);
    let options = CqueryOptions::default();
    t.helper.set_query_settings(&[Setting::IncludeAspects]);
    (t, options, Arc::new(StoredEventHandler::new()))
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/TransitionsOutputFormatterTest.java:222 TransitionsOutputFormatterTest.setUpRules
fn set_up_rules(t: &mut AbstractQueryTest) {
    // The anonymous TransitionFactory<RuleTransitionData> of setUpRules (its class's simple name
    // is ""); it defines no equals, so it compares by identity.
    // Java: src/test/java/com/google/devtools/build/lib/query2/cquery/TransitionsOutputFormatterTest.java:224 TransitionsOutputFormatterTest.setUpRules
    let infix_trimming_transition_factory = NativeTestTransitionFactory::rule("", |rule_data| {
        if !rule_data.rule.get_name().contains("trimmed") {
            return ConfigurationTransition::NoTransition;
        }
        // rename the transition so it's distinguishable from the others in tests
        ConfigurationTransition::Native(Arc::new(FooPatchTransition::new(
            "SET BY TRIM",
            "FooPatchTransition(trim)",
        )))
    });
    let rule_class_transition = foo_patch_rule_transition_factory("SET BY RULE CLASS PATCH");
    let attribute_patch_transition = foo_patch_attr_transition_factory("SET BY PATCH");
    let attribute_split_transitions =
        foo_split_transition_factory("SET BY SPLIT 1", "SET BY SPLIT 2");

    let rule_with_transitions = MockRule::new(move || {
        let rule_class_transition = rule_class_transition.clone();
        let attribute_patch_transition = attribute_patch_transition.clone();
        let attribute_split_transitions = attribute_split_transitions.clone();
        MockRule::define_custom(
            "my_rule",
            Arc::new(move |builder, _env| {
                builder
                    .cfg(rule_class_transition.clone())
                    .add(&attribute("patched", Type::LabelList, |a| {
                        a.allowed_file_types(FileTypeSet::AnyFile)
                            .cfg(attribute_patch_transition.clone());
                    }))
                    .add(&attribute("split", Type::Label, |a| {
                        a.allowed_file_types(FileTypeSet::AnyFile)
                            .cfg(attribute_split_transitions.clone());
                    }));
            }),
        )
    });
    let simple_rule = MockRule::new(|| {
        MockRule::define_custom(
            "simple_rule",
            Arc::new(|builder, _env| {
                builder.add(&attribute("deps", Type::LabelList, |a| {
                    a.allowed_file_types(FileTypeSet::AnyFile);
                }));
            }),
        )
    });

    let mut builder = t.set_rule_class_providers(vec![rule_with_transitions, simple_rule]);
    builder
        .analysis_builder()
        .override_trimming_transition_factory_for_testing(infix_trimming_transition_factory);
    t.helper.use_rule_class_provider(builder.build());
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/TransitionsOutputFormatterTest.java:276 TransitionsOutputFormatterTest.getOutput
fn get_output(
    t: &mut AbstractQueryTest,
    options: &mut CqueryOptions,
    reporter: &Arc<StoredEventHandler>,
    query_expression: &str,
    verbosity: Transitions,
) -> Vec<String> {
    let target_pattern_set =
        collect_target_patterns_with_default_functions(EnvironmentKind::Cquery, query_expression);
    t.helper.set_query_settings(&[Setting::NoImplicitDeps]);
    let env = t
        .helper
        .get_configured_target_query_environment(&target_pattern_set, &[])
        .unwrap_or_else(|e| panic!("getPostAnalysisQueryEnvironment threw: {e:?}"));
    options.transitions = verbosity;
    // TODO(blaze-configurability): Test late-bound attributes.
    let executor = t.helper.t.skyframe_executor();
    let callback = TransitionsOutputFormatterCallback::new(
        CqueryThreadsafeCallback::new(
            reporter.clone(),
            options,
            /* out= */ None,
            executor,
            &env,
            /* uniquify_results= */ false,
        ),
        executor,
        LabelPrinter::legacy(),
    );
    let expression = blaze_query_engine::QueryExpression::parse(query_expression, &env)
        .unwrap_or_else(|e| panic!("QuerySyntaxException: {}", e.get_message()));
    env.evaluate_query(&expression, &callback)
        .unwrap_or_else(|e| panic!("evaluateQuery threw: {e:?}"));
    callback.get_result()
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/TransitionsOutputFormatterTest.java:64 TransitionsOutputFormatterTest.testTransitions_full
#[test]
fn test_transitions_full() {
    let (mut t, mut options, reporter) = set_up();
    set_up_rules(&mut t);

    t.write_file(
        "test/BUILD",
        &[r#"my_rule(
    name = "rule_with_patch",
    patched = [
        ":foo",
        ":foo2",
        ":trimmed_foo",
    ],
)

my_rule(
    name = "rule_with_split",
    split = ":bar",
)

simple_rule(name = "foo")

simple_rule(name = "foo2")

simple_rule(name = "trimmed_foo")

simple_rule(name = "bar")
"#],
    );

    let result = get_output(
        &mut t,
        &mut options,
        &reporter,
        "deps(//test:rule_with_patch)",
        Transitions::FULL,
    );

    assert!(
        result[0].starts_with("FooPatchRuleTransitionFactory -> //test:rule_with_patch"),
        "{result:?}"
    );
    assert!(
        result[1].starts_with("  patched#//test:foo#FooPatch"),
        "{result:?}"
    );
    assert_eq!(
        result[2],
        "    foo:SET BY RULE CLASS PATCH -> [SET BY PATCH]"
    );
    assert!(
        result[3].starts_with("  patched#//test:foo2#FooPatchAttrTransitionFactory"),
        "{result:?}"
    );
    assert_eq!(result[4], result[2]);
    assert!(
        result[5].starts_with(
            "  patched#//test:trimmed_foo#(FooPatchAttrTransitionFactory + \
             FooPatchTransition(trim))"
        ),
        "{result:?}"
    );
    assert_eq!(
        result[6],
        "    foo:SET BY RULE CLASS PATCH -> [SET BY TRIM]"
    );

    let result = get_output(
        &mut t,
        &mut options,
        &reporter,
        "deps(//test:rule_with_split)",
        Transitions::FULL,
    );
    assert!(
        result[1].starts_with("  split#//test:bar#FooSplitTransitionFactory"),
        "{result:?}"
    );
    // TODO(shahan): the right hand side of the diff below is in split dep ordering, which is
    // dependent on checksum values. It could be brittle.
    assert_eq!(
        result[2],
        "    foo:SET BY RULE CLASS PATCH -> [SET BY SPLIT 2, SET BY SPLIT 1]"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/TransitionsOutputFormatterTest.java:115 TransitionsOutputFormatterTest.testTransitions_lite
#[test]
fn test_transitions_lite() {
    let (mut t, mut options, reporter) = set_up();
    set_up_rules(&mut t);

    t.write_file(
        "test/BUILD",
        &[r#"my_rule(
    name = "rule_with_patch",
    patched = [
        ":foo",
        ":foo2",
    ],
)

my_rule(
    name = "rule_with_split",
    split = ":bar",
)

simple_rule(name = "foo")

simple_rule(name = "foo2")

simple_rule(name = "bar")
"#],
    );

    let result = get_output(
        &mut t,
        &mut options,
        &reporter,
        "deps(//test:rule_with_patch)",
        Transitions::LITE,
    );

    assert!(
        result[0].starts_with("FooPatchRuleTransitionFactory -> //test:rule_with_patch"),
        "{result:?}"
    );
    assert!(
        result[1].starts_with("  patched#//test:foo#FooPatchAttrTransitionFactory"),
        "{result:?}"
    );
    assert!(
        result[2].starts_with("  patched#//test:foo2#FooPatchAttrTransitionFactory"),
        "{result:?}"
    );

    let result = get_output(
        &mut t,
        &mut options,
        &reporter,
        "deps(//test:rule_with_split)",
        Transitions::LITE,
    );
    assert!(
        result[0].starts_with("FooPatchRuleTransitionFactory -> //test:rule_with_split"),
        "{result:?}"
    );
    assert!(
        result[1].starts_with("  split#//test:bar#FooSplitTransitionFactory"),
        "{result:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/TransitionsOutputFormatterTest.java:153 TransitionsOutputFormatterTest.testTransitions_getRightConfigurations
#[test]
fn test_transitions_get_right_configurations() {
    let (mut t, mut options, reporter) = set_up();
    set_up_rules(&mut t);

    t.write_file(
        "test/BUILD",
        &[r#"my_rule(
    name = "rule_with_patch",
    patched = [":foo"],
)

simple_rule(name = "foo")
"#],
    );

    let result = get_output(
        &mut t,
        &mut options,
        &reporter,
        "deps(//test:rule_with_patch)",
        Transitions::LITE,
    );
    let dep_entry = &result[2];
    // depEntry is "//test:rule_with_path (<config_id>)". This gets just "<config_id>".
    let post_patch_config = &dep_entry[dep_entry.rfind('(').unwrap() + 1..dep_entry.len() - 1];
    assert!(result[1].ends_with(post_patch_config), "{result:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/TransitionsOutputFormatterTest.java:176 TransitionsOutputFormatterTest.testTransitions_noTransitions
#[test]
fn test_transitions_no_transitions() {
    let (mut t, mut options, reporter) = set_up();
    set_up_rules(&mut t);
    t.write_file("test/BUILD", &["simple_rule(name = 'foo')"]);

    let result = get_output(
        &mut t,
        &mut options,
        &reporter,
        "//test:foo",
        Transitions::NONE,
    );
    assert!(result.is_empty(), "{result:?}");
    let events = reporter.get_events();
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(
        events[0].get_message(),
        "Instead of using --output=transitions, set the --transitions flag explicitly to 'lite' \
         or 'full'"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/TransitionsOutputFormatterTest.java:192 TransitionsOutputFormatterTest.nonAttributeDependencySkipped
#[test]
fn non_attribute_dependency_skipped() {
    let (mut t, mut options, reporter) = set_up();
    set_up_rules(&mut t);

    // A visibility dependency on a package_group produces a
    // DependencyKind.NonAttributeDependencyKind. This test checks that the existence of those
    // attribute types doesn't crash cquery.

    t.write_file(
        "test/BUILD",
        &[r#"package_group(
    name = "custom_visibility",
    packages = ["//test/..."],
)

simple_rule(
    name = "child",
)

simple_rule(
    name = "parent",
    visibility = [":custom_visibility"],
    deps = [":child"],
)
"#],
    );

    // getOutput(...) isNotNull: a list is always returned.
    let _ = get_output(
        &mut t,
        &mut options,
        &reporter,
        "deps(//test:parent)",
        Transitions::LITE,
    );
    assert!(
        reporter.get_events().is_empty(),
        "{:?}",
        reporter.get_events()
    );
}
