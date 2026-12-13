//! Java's `ProtoOutputFormatterCallbackTest`
//! (src/test/java/com/google/devtools/build/lib/query2/cquery/ProtoOutputFormatterCallbackTest.java).
//!
//! The class extends `ConfiguredTargetQueryTest`, so Java also runs every inherited
//! `AbstractQueryTest`/`PostAnalysisQueryTest` test in it; those run once, in
//! `configured_target_query_semantics_test.rs`. This file has the class's own tests.

mod common;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use blaze_cquery::cquery::cquery_threadsafe_callback::CqueryThreadsafeCallback;
use blaze_cquery::cquery::proto_output_formatter_callback::{
    OutputType, ProtoOutputFormatterCallback,
};
use blaze_optdefs::command::aspect_resolver::AspectResolverMode;
use blaze_optdefs::command::cquery_options::{CqueryOptions, Transitions};
use blaze_packages::target::LabelPrinter;
use blaze_protos::analysis::{Configuration, ConfiguredTarget, CqueryResult};
use blaze_protos::blaze_query::ConfiguredRuleInput;
use blaze_query_engine::Setting;
use blaze_query_testing::{EnvironmentKind, collect_target_patterns_with_default_functions};
use common::{AbstractQueryTest, PLATFORM_LABEL, Suite};
use prost::Message;

/// `new CqueryOptions()`: Java's fields at their zero values (`false`, `0`, `null`) except
/// `protoOutputRuleAttributes = ImmutableList.of("all")`, the one field with an initializer.
///
/// PORT: Blaze's options start at the options' defaults; the options whose default is not the
/// zero value are set back here. `transitions` (Java `null`) is left at its default `NONE`;
/// every test that reads it sets it.
fn java_new_cquery_options() -> CqueryOptions {
    let mut options = CqueryOptions::default();
    options.include_tool_deps = false;
    options.include_implicit_deps = false;
    options.include_no_dep_deps = false;
    options.use_aspects = false;
    options.incompatible_package_group_includes_double_slash = false;
    options.proto_include_locations = false;
    options.proto_include_default_values = false;
    options.proto_flatten_selects = false;
    options.proto_output_rule_attributes = vec!["all".to_owned()];
    options.proto_include_rule_inputs_and_outputs = false;
    options.proto_include_starlark_rule_env = false;
    options.graph_node_string_limit = 0;
    options.graph_factored = false;
    options.proto_include_configurations = false;
    options
}

/// The fixture: `setUpCqueryOptions` (`@Before`).
// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ProtoOutputFormatterCallbackTest.java:83 ProtoOutputFormatterCallbackTest.setUpCqueryOptions
fn set_up() -> (AbstractQueryTest, CqueryOptions) {
    let mut t = AbstractQueryTest::new(Suite::Cquery);
    let mut options = java_new_cquery_options();
    // options.aspectDeps impacts how proto and similar output formatters output aspect results.
    // Setting.INCLUDE_ASPECTS impacts whether or not aspect dependencies are included when
    // following target deps. See CommonQueryOptions for further flag details.
    options.aspect_deps = AspectResolverMode::OFF;
    t.helper.set_query_settings(&[Setting::IncludeAspects]);
    options.proto_include_configurations = true;
    options.proto_include_rule_inputs_and_outputs = true;
    (t, options)
}

/// `getProtoOutput(queryExpression, CqueryResult.parser())`: the binary proto output of the
/// query (`queryAndGetInputStream` with `OutputType.BINARY`).
// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ProtoOutputFormatterCallbackTest.java:817 ProtoOutputFormatterCallbackTest.getProtoOutput
// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ProtoOutputFormatterCallbackTest.java:854 ProtoOutputFormatterCallbackTest.queryAndGetInputStream
fn get_proto_output(
    t: &mut AbstractQueryTest,
    options: &CqueryOptions,
    query_expression: &str,
) -> CqueryResult {
    let bytes = query_and_get_input_stream(t, options, query_expression, OutputType::BINARY);
    CqueryResult::decode(bytes.as_slice()).expect("a CqueryResult")
}

/// `queryAndGetInputStream(queryExpression, outputType)`: the formatter's output bytes.
// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ProtoOutputFormatterCallbackTest.java:854 ProtoOutputFormatterCallbackTest.queryAndGetInputStream
fn query_and_get_input_stream(
    t: &mut AbstractQueryTest,
    options: &CqueryOptions,
    query_expression: &str,
    output_type: OutputType,
) -> Vec<u8> {
    let target_pattern_set =
        collect_target_patterns_with_default_functions(EnvironmentKind::Cquery, query_expression);
    let env = t
        .helper
        .get_configured_target_query_environment(&target_pattern_set, &[])
        .unwrap_or_else(|e| panic!("getPostAnalysisQueryEnvironment threw: {e:?}"));
    let expression = blaze_query_engine::QueryExpression::parse(query_expression, &env)
        .unwrap_or_else(|e| panic!("QuerySyntaxException: {}", e.get_message()));

    let out: Rc<RefCell<Vec<u8>>> = Rc::new(RefCell::new(Vec::new()));
    let reporter = t.helper.t.event_handler();
    {
        let executor = t.helper.t.skyframe_executor();
        // options.aspectDeps.createResolver(packageManager, NullEventHandler.INSTANCE)
        // PORT: NullEventHandler has no Arc form; the resolver of every test here is the
        // NullAspectResolver (aspectDeps OFF), which reports nothing.
        let resolver = blaze_query::query::aspectresolvers::aspect_resolver::create_resolver(
            options.aspect_deps,
            Arc::new(
                blaze_cquery::commands::query_adapters::PackageManagerTargetProvider(
                    executor.get_package_manager().clone(),
                ),
            ),
            reporter.clone(),
        );
        let callback = ProtoOutputFormatterCallback::new(
            CqueryThreadsafeCallback::new(
                reporter,
                options,
                Some(out.clone()),
                executor,
                &env,
                /* uniquify_results= */ false,
            ),
            resolver,
            output_type,
            LabelPrinter::legacy(),
            executor.get_digest_function(),
        );
        env.evaluate_query(&expression, &callback)
            .unwrap_or_else(|e| panic!("evaluateQuery threw: {e:?}"));
    }
    let bytes = out.borrow().clone();
    bytes
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ProtoOutputFormatterCallbackTest.java:628 ProtoOutputFormatterCallbackTest.getConfigurationForId
fn get_configuration_for_id(configurations: &[Configuration], id: u32) -> Configuration {
    configurations
        .iter()
        .find(|c| c.id == id)
        .cloned()
        .expect("a configuration with that id")
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ProtoOutputFormatterCallbackTest.java:632 ProtoOutputFormatterCallbackTest.getRuleProtoByName
fn get_rule_proto_by_name(results_list: &[ConfiguredTarget], s: &str) -> ConfiguredTarget {
    results_list
        .iter()
        .find(|result| rule_name(result) == s)
        .cloned()
        .unwrap_or_else(|| panic!("no result named {s}"))
}

fn rule_name(result: &ConfiguredTarget) -> &str {
    result
        .target
        .as_ref()
        .and_then(|t| t.rule.as_ref())
        .map(|r| r.name.as_str())
        .unwrap_or("")
}

fn rule_of(result: &ConfiguredTarget) -> &blaze_protos::blaze_query::Rule {
    result
        .target
        .as_ref()
        .and_then(|t| t.rule.as_ref())
        .expect("a rule target")
}

fn configured_rule_input(label: &str, checksum: &str, id: u32) -> ConfiguredRuleInput {
    ConfiguredRuleInput {
        label: Some(label.to_owned()),
        configuration_checksum: Some(checksum.to_owned()),
        configuration_id: Some(id),
    }
}

/// `assertThat(configuration).ignoringFieldDescriptors(checksum, mnemonic, id, fragments,
/// fragment_options).isEqualTo(expected)`.
fn assert_configuration_equals_ignoring(
    actual: &Configuration,
    platform_name: &str,
    is_tool: bool,
) {
    let mut actual = actual.clone();
    actual.checksum = String::new();
    actual.mnemonic = String::new();
    actual.id = 0;
    actual.fragments.clear();
    actual.fragment_options.clear();
    assert_eq!(
        actual,
        Configuration {
            platform_name: platform_name.to_owned(),
            is_tool,
            ..Default::default()
        }
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ProtoOutputFormatterCallbackTest.java:349 ProtoOutputFormatterCallbackTest.testConfigurationCPU
// @SuppressWarnings("deprecation"): ConfiguredTarget.configuration is deprecated in the proto.
#[allow(deprecated)]
fn test_configuration_cpu(
    bep_cpu_from_platform: &str,
    platform_to_cpu_map: &str,
    platform_name: &str,
) {
    let (mut t, mut options) = set_up();
    options.transitions = Transitions::NONE;

    let mut args: Vec<String> = vec![
        "--cpu=cpu_val".to_owned(),
        "--host_cpu=cpu_val".to_owned(),
        format!("--platforms={PLATFORM_LABEL}"),
        format!("--host_platform={PLATFORM_LABEL}"),
        format!("--incompatible_bep_cpu_from_platform={bep_cpu_from_platform}"),
    ];
    if !platform_to_cpu_map.is_empty() {
        args.push(format!(
            "--experimental_override_platform_cpu_name={PLATFORM_LABEL}={platform_to_cpu_map}"
        ));
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    t.helper.use_configuration(&args);

    t.write_file(
        "test/defs.bzl",
        &["def _my_rule_impl(ctx):
    return []

my_rule = rule(
    implementation = _my_rule_impl,
    attrs = {'dep': attr.label(cfg = \"exec\")},
)
"],
    );
    t.write_file(
        "test/BUILD",
        &["load(\":defs.bzl\", \"my_rule\")
my_rule(name = \"my_rule\", dep = \":dep\")
my_rule(name = \"dep\")
"],
    );

    let cquery_result = get_proto_output(&mut t, &options, "deps(//test:my_rule)");
    let configurations = &cquery_result.configurations;
    let results_list = &cquery_result.results;

    let my_rule_proto = get_rule_proto_by_name(results_list, "//test:my_rule");
    let rule_configuration =
        get_configuration_for_id(configurations, my_rule_proto.configuration_id);
    assert_eq!(
        rule_configuration.checksum,
        my_rule_proto
            .configuration
            .as_ref()
            .expect("a configuration")
            .checksum
    );
    assert_configuration_equals_ignoring(&rule_configuration, platform_name, false);

    let dep_rule_proto = get_rule_proto_by_name(results_list, "//test:dep");
    let dep_configuration =
        get_configuration_for_id(configurations, dep_rule_proto.configuration_id);
    assert_eq!(
        dep_configuration.checksum,
        dep_rule_proto
            .configuration
            .as_ref()
            .expect("a configuration")
            .checksum
    );
    assert_configuration_equals_ignoring(&dep_configuration, platform_name, true);
}

// The four @TestParameters of testConfigurationCPU.
#[test]
fn test_configuration_cpu_bep_cpu_from_platform_false_no_map() {
    test_configuration_cpu("False", "", "cpu_val");
}

#[test]
fn test_configuration_cpu_bep_cpu_from_platform_false_with_map() {
    test_configuration_cpu("False", "new_cpu_name", "cpu_val");
}

#[test]
fn test_configuration_cpu_bep_cpu_from_platform_true_no_map() {
    test_configuration_cpu("True", "", "x86_64");
}

#[test]
fn test_configuration_cpu_bep_cpu_from_platform_true_with_map() {
    test_configuration_cpu("True", "new_cpu_name", "new_cpu_name");
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ProtoOutputFormatterCallbackTest.java:425 ProtoOutputFormatterCallbackTest.configuredRuleInputsFromAspects
#[test]
fn configured_rule_inputs_from_aspects() {
    let (mut t, mut options) = set_up();
    options.transitions = Transitions::LITE;
    t.write_file(
        "test/BUILD",
        &["load(\":defs.bzl\", \"my_rule\")
my_rule(
    name = \"parent\",
    deps = [\":child\"],
)
my_rule(name = \"child\")
my_rule(name = \"aspect_exec_config_dep\")
my_rule(name = \"aspect_same_config_dep\")
"],
    );
    t.write_file(
        "test/defs.bzl",
        &["my_aspect = aspect(
    implementation = lambda target, ctx: [],
    attr_aspects = [\"deps\"],
    attrs = {
        \"_aspect_exec_deps\": attr.label_list(
            cfg = \"exec\",
            default = [\":aspect_exec_config_dep\"]
        ),
        \"_aspect_deps\": attr.label_list(default = [\":aspect_same_config_dep\"]),
    }
)
my_rule = rule(
    implementation = lambda ctx: [],
    attrs = { \"deps\": attr.label_list(aspects = [my_aspect]) }
)
"],
    );

    t.helper.set_query_settings(&[Setting::IncludeAspects]);
    let cquery_result = get_proto_output(&mut t, &options, "deps(//test:parent)");
    let configurations = &cquery_result.configurations;
    // Target config, exec config, host platform config.
    assert_eq!(configurations.len(), 3, "{configurations:?}");

    let results_list = &cquery_result.results;
    let parent_rule_proto = get_rule_proto_by_name(results_list, "//test:parent");
    let direct_dep_proto = get_rule_proto_by_name(results_list, "//test:child");
    let aspect_dep_same_config_proto =
        get_rule_proto_by_name(results_list, "//test:aspect_same_config_dep");
    let aspect_dep_exec_config_proto =
        get_rule_proto_by_name(results_list, "//test:aspect_exec_config_dep");

    let inputs = &rule_of(&parent_rule_proto).configured_rule_input;
    for (label, proto) in [
        ("//test:child", &direct_dep_proto),
        (
            "//test:aspect_same_config_dep",
            &aspect_dep_same_config_proto,
        ),
        (
            "//test:aspect_exec_config_dep",
            &aspect_dep_exec_config_proto,
        ),
    ] {
        let expected = configured_rule_input(
            label,
            &get_configuration_for_id(configurations, proto.configuration_id).checksum,
            proto.configuration_id,
        );
        assert!(inputs.contains(&expected), "{expected:?} not in {inputs:?}");
    }

    assert_eq!(
        parent_rule_proto.configuration_id,
        direct_dep_proto.configuration_id
    );
    assert_eq!(
        parent_rule_proto.configuration_id,
        aspect_dep_same_config_proto.configuration_id
    );
    assert_ne!(
        parent_rule_proto.configuration_id,
        aspect_dep_exec_config_proto.configuration_id
    );
}

/// Tests an alias's output.
// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ProtoOutputFormatterCallbackTest.java:514 ProtoOutputFormatterCallbackTest.aliasOutput
#[test]
fn alias_output() {
    let (mut t, mut options) = set_up();
    t.write_file(
        "fake_licenses/BUILD",
        &["load(\"//test:defs.bzl\", \"my_rule\")
my_rule(name = \"license\")
"],
    );
    t.write_file(
        "test/BUILD",
        &["load(\":defs.bzl\", \"my_rule\")
package(
    default_applicable_licenses = [\"//fake_licenses:license\"],
)
alias(
    name = \"my_alias\",
    actual = \":my_target\",
)
my_rule(name = \"my_target\")
"],
    );
    t.write_file(
        "test/defs.bzl",
        &["my_rule = rule(
    implementation = lambda ctx: [],
    attrs = {},
)
"],
    );

    options.transitions = Transitions::LITE;
    let cquery_result = get_proto_output(&mut t, &options, "deps(//test:my_alias)");

    let alias_proto = get_rule_proto_by_name(&cquery_result.results, "//test:my_alias");
    let actual_proto = get_rule_proto_by_name(&cquery_result.results, "//test:my_target");
    let actual_license = get_rule_proto_by_name(&cquery_result.results, "//fake_licenses:license");

    // Expect the alias's "name" field references the alias's label, not its actual.
    let alias_rule = rule_of(&alias_proto);
    assert_eq!(alias_rule.name, "//test:my_alias");
    assert_eq!(alias_rule.rule_input, vec!["//test:my_target".to_owned()]);
    let configurations = &cquery_result.configurations;
    let expected = [
        configured_rule_input(
            "//test:my_target",
            &get_configuration_for_id(configurations, actual_proto.configuration_id).checksum,
            actual_proto.configuration_id,
        ),
        // Don't use the aliases' configuration because top-level aliases include test
        // configuration, which all non-test deps trim out.
        configured_rule_input(
            "//fake_licenses:license",
            &get_configuration_for_id(configurations, actual_license.configuration_id).checksum,
            actual_license.configuration_id,
        ),
    ];
    for e in &expected {
        assert!(
            alias_rule.configured_rule_input.contains(e),
            "{e:?} not in {:?}",
            alias_rule.configured_rule_input
        );
    }
}

/// Tests output where one of the deps is an alias.
// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ProtoOutputFormatterCallbackTest.java:583 ProtoOutputFormatterCallbackTest.outputOnAliasDep
#[test]
fn output_on_alias_dep() {
    let (mut t, mut options) = set_up();
    t.write_file(
        "test/BUILD",
        &["load(\":defs.bzl\", \"my_rule\")
my_rule(
    name = \"my_target\",
    deps = [\":my_alias\"],
)
alias(
    name = \"my_alias\",
    actual = \":my_child\",
)
my_rule(name = \"my_child\")
"],
    );
    t.write_file(
        "test/defs.bzl",
        &["my_rule = rule(
    implementation = lambda ctx: [],
    attrs = { \"deps\": attr.label_list() },
)
"],
    );

    options.transitions = Transitions::LITE;
    let cquery_result = get_proto_output(&mut t, &options, "deps(//test:my_target)");
    let target = get_rule_proto_by_name(&cquery_result.results, "//test:my_target");
    let target_rule = rule_of(&target);

    assert!(
        target_rule
            .rule_input
            .contains(&"//test:my_alias".to_owned())
    );
    assert!(
        !target_rule
            .rule_input
            .contains(&"//test:my_child".to_owned())
    );
    let configured_labels: Vec<&str> = target_rule
        .configured_rule_input
        .iter()
        .map(|s| s.label.as_deref().unwrap_or(""))
        .collect();
    assert!(configured_labels.contains(&"//test:my_alias"));
    assert!(!configured_labels.contains(&"//test:my_child"));
}

// ---------------------------------------------------------------------------------------------
// Tests on native mock rules (`helper.useRuleClassProvider(setRuleClassProviders(...))`).
// ---------------------------------------------------------------------------------------------

use blaze_packages::native_rules::exec_transition_factory;
use blaze_packages::types::{FileTypeSet, Type};
use blaze_sky_top::testing::test_rule_class_provider::{MockRule, attribute};

/// `attr(name, LABEL_LIST).allowedFileTypes(FileTypeSet.ANY_FILE)`.
fn any_file_label_list(name: &str) -> blaze_packages::attribute::AttributeBuilder {
    attribute(name, Type::LabelList, |a| {
        a.allowed_file_types(FileTypeSet::AnyFile);
    })
}

/// `MockRule.define("my_rule", (builder, env) -> builder.add(deps))`.
fn deps_rule() -> MockRule {
    MockRule::new(|| {
        MockRule::define_custom(
            "my_rule",
            Arc::new(|builder, _env| {
                builder.add(&any_file_label_list("deps"));
            }),
        )
    })
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ProtoOutputFormatterCallbackTest.java:813 ProtoOutputFormatterCallbackTest.getSimpleRule
fn get_simple_rule() -> MockRule {
    MockRule::new(|| MockRule::define("simple_rule", vec![]))
}

/// The `deps` attribute's `string_list_value` of a rule result.
fn deps_attribute_values(result: &ConfiguredTarget) -> Option<Vec<String>> {
    rule_of(result)
        .attribute
        .iter()
        .find(|a| a.name == "deps")
        .map(|a| a.string_list_value.clone())
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ProtoOutputFormatterCallbackTest.java:97 ProtoOutputFormatterCallbackTest.testSelectInAttribute
#[test]
fn test_select_in_attribute() {
    let (mut t, options) = set_up();
    let builder = t.set_rule_class_providers(vec![deps_rule()]);
    t.helper.use_rule_class_provider(builder.build());

    t.write_file(
        "test/BUILD",
        &[r#"my_rule(
    name = "my_rule",
    deps = select({
        ":garfield": [
            "lasagna.java",
            "naps.java",
        ],
        "//conditions:default": ["mondays.java"],
    }),
)

config_setting(
    name = "garfield",
    values = {"foo": "cat"},
)
"#],
    );

    t.helper.set_query_settings(&[Setting::NoImplicitDeps]);
    let results = get_proto_output(&mut t, &options, "//test:my_rule").results;
    assert_eq!(results.len(), 1);
    if let Some(values) = deps_attribute_values(&results[0]) {
        assert_eq!(values, vec!["//test:mondays.java".to_owned()]);
    }

    t.helper.use_configuration(&["--foo=cat"]);
    let results = get_proto_output(&mut t, &options, "//test:my_rule").results;
    assert_eq!(results.len(), 1);
    if let Some(values) = deps_attribute_values(&results[0]) {
        assert_eq!(
            values,
            vec![
                "//test:lasagna.java".to_owned(),
                "//test:naps.java".to_owned()
            ]
        );
    }
}

/// `getKeyedTargetByLabel(eval(query), label).getConfigurationChecksum()`.
// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ProtoOutputFormatterCallbackTest.java:621 ProtoOutputFormatterCallbackTest.getKeyedTargetByLabel
fn configuration_checksum_of(t: &mut AbstractQueryTest, query: &str, label: &str) -> String {
    let result = t.eval_result(query);
    let indexes: Vec<usize> = (0..result.labels.len())
        .filter(|i| result.labels[*i] == label)
        .collect();
    assert_eq!(indexes.len(), 1, "{label} in {:?}", result.labels);
    t.get_configuration(&result, indexes[0])
        .map(|c| c.checksum().to_owned())
        .unwrap_or_default()
}

fn is_in_order(names: &[&str]) -> bool {
    names.windows(2).all(|w| w[0] <= w[1])
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ProtoOutputFormatterCallbackTest.java:161 ProtoOutputFormatterCallbackTest.testConfigurations
// @SuppressWarnings("deprecation"): ConfiguredTarget.configuration is deprecated in the proto.
#[test]
#[allow(deprecated)]
fn test_configurations() {
    let (mut t, mut options) = set_up();
    options.transitions = Transitions::LITE;

    let rule_with_patch = MockRule::new(|| {
        MockRule::define_custom(
            "my_rule",
            Arc::new(|builder, _env| {
                builder.add(&attribute("deps", Type::LabelList, |a| {
                    a.allowed_file_types(FileTypeSet::AnyFile)
                        .cfg(exec_transition_factory());
                }));
            }),
        )
    });
    let parent_rule_class = MockRule::new(|| {
        MockRule::define_custom(
            "parent_rule",
            Arc::new(|builder, _env| {
                builder
                    .add(&any_file_label_list("deps"))
                    .add(&any_file_label_list("srcs"));
            }),
        )
    });
    let builder =
        t.set_rule_class_providers(vec![rule_with_patch, parent_rule_class, get_simple_rule()]);
    t.helper.use_rule_class_provider(builder.build());

    t.write_file(
        "test/BUILD",
        &[r#"parent_rule(
    name = "parent_rule",
    srcs = ["parent.source"],
    deps = [":transition_rule"],
)

my_rule(
    name = "transition_rule",
    deps = [
        ":dep",
        ":patched",
    ],
)

simple_rule(name = "dep")
"#],
    );

    t.helper.set_query_settings(&[Setting::NoImplicitDeps]);
    let cquery_result = get_proto_output(&mut t, &options, "deps(//test:parent_rule)");
    let configurations = &cquery_result.configurations;
    let results_list = &cquery_result.results;

    let parent_rule_proto = get_rule_proto_by_name(results_list, "//test:parent_rule");
    let parent_rule_checksum =
        configuration_checksum_of(&mut t, "deps(//test:parent_rule)", "//test:parent_rule");
    assert_eq!(
        parent_rule_proto.configuration.as_ref().unwrap().checksum,
        parent_rule_checksum
    );

    let parent_configuration =
        get_configuration_for_id(configurations, parent_rule_proto.configuration_id);
    assert_eq!(parent_configuration.checksum, parent_rule_checksum);
    // ignoringFieldDescriptors(checksum, id, fragments, fragment_options)
    {
        let mut c = parent_configuration.clone();
        c.checksum = String::new();
        c.id = 0;
        c.fragments.clear();
        c.fragment_options.clear();
        assert_eq!(
            c,
            Configuration {
                mnemonic: "k8-fastbuild".to_owned(),
                platform_name: "k8".to_owned(),
                is_tool: false,
                ..Default::default()
            }
        );
    }

    let fragments_list = &parent_configuration.fragments;
    let names: Vec<&str> = fragments_list.iter().map(|f| f.name.as_str()).collect();
    assert!(is_in_order(&names), "{names:?}");
    assert!(
        fragments_list.contains(&blaze_protos::analysis::Fragment {
            name: "com.google.devtools.build.lib.rules.cpp.CppConfiguration".to_owned(),
            fragment_option_names: vec![
                "com.google.devtools.build.lib.rules.cpp.CppOptions".to_owned()
            ],
            ..Default::default()
        }),
        "{fragments_list:?}"
    );

    let fragment_options_list = &parent_configuration.fragment_options;
    let names: Vec<&str> = fragment_options_list
        .iter()
        .map(|f| f.name.as_str())
        .collect();
    assert!(is_in_order(&names), "{names:?}");

    let option = |name: &str, value: &str| blaze_protos::analysis::Option {
        name: Some(name.to_owned()),
        value: Some(value.to_owned()),
        ..Default::default()
    };
    let apple_fragment_options = fragment_options_list
        .iter()
        .find(|fo| fo.name == "com.google.devtools.build.lib.rules.apple.AppleCommandLineOptions")
        .expect("AppleCommandLineOptions");
    assert!(
        apple_fragment_options
            .options
            .contains(&option("apple_platform_type", "macos"))
    );
    let names: Vec<&str> = apple_fragment_options
        .options
        .iter()
        .map(|o| o.name.as_deref().unwrap_or(""))
        .collect();
    assert!(is_in_order(&names), "{names:?}");

    let cpp_fragment_options = fragment_options_list
        .iter()
        .find(|fo| fo.name == "com.google.devtools.build.lib.rules.cpp.CppOptions")
        .expect("CppOptions");
    assert!(
        cpp_fragment_options
            .options
            .contains(&option("dynamic_mode", "DEFAULT"))
    );
    let names: Vec<&str> = cpp_fragment_options
        .options
        .iter()
        .map(|o| o.name.as_deref().unwrap_or(""))
        .collect();
    assert!(is_in_order(&names), "{names:?}");

    let transition_rule_proto = get_rule_proto_by_name(results_list, "//test:transition_rule");
    let transition_rule_checksum =
        configuration_checksum_of(&mut t, "deps(//test:parent_rule)", "//test:transition_rule");
    assert_eq!(
        transition_rule_proto
            .configuration
            .as_ref()
            .unwrap()
            .checksum,
        transition_rule_checksum
    );

    let transition_configuration =
        get_configuration_for_id(configurations, transition_rule_proto.configuration_id);
    assert_eq!(transition_configuration.checksum, transition_rule_checksum);

    let dep_rule_proto = get_rule_proto_by_name(results_list, "//test:dep");
    let dep_rule_configuration =
        get_configuration_for_id(configurations, dep_rule_proto.configuration_id);
    assert_eq!(dep_rule_configuration.platform_name, "k8");
    // matches("k8-opt-exec.*")
    assert!(
        dep_rule_configuration.mnemonic.starts_with("k8-opt-exec"),
        "{}",
        dep_rule_configuration.mnemonic
    );
    assert!(dep_rule_configuration.is_tool);

    let dep_rule_checksum =
        configuration_checksum_of(&mut t, "deps(//test:parent_rule)", "//test:dep");
    assert_eq!(
        dep_rule_proto.configuration.as_ref().unwrap().checksum,
        dep_rule_checksum
    );

    // Assert the proto checksums for targets in different configurations are not the same.
    assert_ne!(
        dep_rule_configuration.checksum,
        transition_configuration.checksum
    );
    // Targets without a configuration have a configuration_id of 0.
    let file_target_proto = results_list
        .iter()
        .find(|result| {
            result
                .target
                .as_ref()
                .and_then(|t| t.source_file.as_ref())
                .is_some_and(|f| f.name == "//test:patched")
        })
        .expect("//test:patched");
    assert_eq!(file_target_proto.configuration_id, 0);

    let parent_checksum = parent_rule_proto
        .configuration
        .as_ref()
        .unwrap()
        .checksum
        .clone();
    let mut actual = rule_of(&parent_rule_proto).configured_rule_input.clone();
    let mut expected = vec![
        // Targets whose deps have no transitions should appear with identifical configuration
        // information to their parent:
        configured_rule_input(
            "//test:transition_rule",
            &parent_checksum,
            parent_rule_proto.configuration_id,
        ),
        // Source file deps have no configurations:
        ConfiguredRuleInput {
            label: Some("//test:parent.source".to_owned()),
            ..Default::default()
        },
    ];
    // containsExactly: any order.
    let key = |i: &ConfiguredRuleInput| format!("{i:?}");
    actual.sort_by_key(key);
    expected.sort_by_key(key);
    assert_eq!(actual, expected);

    // Targets with deps with transitions should show distinct configurations.
    let patched_configured_rule_input = ConfiguredRuleInput {
        label: Some("//test:patched".to_owned()),
        ..Default::default()
    };
    let dep_configured_rule_input = configured_rule_input(
        "//test:dep",
        &dep_rule_proto.configuration.as_ref().unwrap().checksum,
        dep_rule_proto.configuration_id,
    );
    let configured_rule_inputs = &rule_of(&transition_rule_proto).configured_rule_input;
    assert!(configured_rule_inputs.contains(&patched_configured_rule_input));
    assert!(configured_rule_inputs.contains(&dep_configured_rule_input));
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ProtoOutputFormatterCallbackTest.java:641 ProtoOutputFormatterCallbackTest.testAlias
#[test]
fn test_alias() {
    let (mut t, options) = set_up();
    let builder = t.set_rule_class_providers(vec![get_simple_rule()]);
    t.helper.use_rule_class_provider(builder.build());

    t.write_file(
        "test/BUILD",
        &[r#"simple_rule(name = "my_rule")

alias(
    name = "my_alias",
    actual = ":my_rule",
)
"#],
    );

    t.helper.set_query_settings(&[Setting::NoImplicitDeps]);
    let results = get_proto_output(&mut t, &options, "//test:my_alias").results;
    assert_eq!(results.len(), 1);
    let alias = &results[0];

    assert_eq!(rule_of(alias).name, "//test:my_alias");
    assert_eq!(rule_of(alias).rule_input, vec!["//test:my_rule".to_owned()]);
}

/* See b/209787345 for context. */
// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ProtoOutputFormatterCallbackTest.java:669 ProtoOutputFormatterCallbackTest.testAlias_withSelect
#[test]
fn test_alias_with_select() {
    let (mut t, options) = set_up();
    let builder = t.set_rule_class_providers(vec![get_simple_rule()]);
    t.helper.use_rule_class_provider(builder.build());

    t.write_file(
        "test/BUILD",
        &[r#"alias(
    name = "my_alias_rule",
    actual = select({
        ":config1": ":target1",
        "//conditions:default": ":target2",
    }),
)

config_setting(
    name = "config1",
    values = {"foo": "woof"},
)

simple_rule(name = "target1")

simple_rule(name = "target2")
"#],
    );
    t.helper.use_configuration(&["--foo=woof"]);
    t.helper.set_query_settings(&[Setting::NoImplicitDeps]);

    t.helper.set_query_settings(&[Setting::NoImplicitDeps]);
    let results = get_proto_output(&mut t, &options, "deps(//test:my_alias_rule)").results;

    let dep_names: Vec<String> = results.iter().map(|r| rule_name(r).to_owned()).collect();
    // The alias also includes platform info since aliases with select() trigger toolchain
    // resolution. We're not interested in those here.
    for expected in ["//test:my_alias_rule", "//test:config1", "//test:target1"] {
        assert!(dep_names.contains(&expected.to_owned()), "{dep_names:?}");
    }
}

// ---------------------------------------------------------------------------------------------
// The other output formats, compared with Truth's `ignoringRepeatedFieldOrder()`.
// ---------------------------------------------------------------------------------------------

use blaze_protos::JavaMessage;
use blaze_protos::dynamic_message::{DynamicMessage, Value};

/// `getProtoFromTextprotoOutput(queryExpression, prototype)`.
// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ProtoOutputFormatterCallbackTest.java:834 ProtoOutputFormatterCallbackTest.getProtoFromTextprotoOutput
fn get_proto_from_textproto_output<M: JavaMessage>(
    t: &mut AbstractQueryTest,
    options: &CqueryOptions,
    query_expression: &str,
) -> M {
    let bytes = query_and_get_input_stream(t, options, query_expression, OutputType::TEXT);
    let mut builder = M::default();
    blaze_protos::text_format::get_parser()
        .merge(&String::from_utf8(bytes).expect("UTF-8"), &mut builder)
        .unwrap_or_else(|e| panic!("ParseException: {e:?}"));
    builder
}

/// `getProtoFromJsonprotoOutput(queryExpression, prototype)`.
// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ProtoOutputFormatterCallbackTest.java:844 ProtoOutputFormatterCallbackTest.getProtoFromJsonprotoOutput
fn get_proto_from_jsonproto_output<M: JavaMessage>(
    t: &mut AbstractQueryTest,
    options: &CqueryOptions,
    query_expression: &str,
) -> M {
    let bytes = query_and_get_input_stream(t, options, query_expression, OutputType::JSON);
    let mut builder = M::default();
    blaze_protos::json::JsonFormat::parser()
        .merge(&String::from_utf8(bytes).expect("UTF-8"), &mut builder)
        .unwrap_or_else(|e| panic!("InvalidProtocolBufferException: {e:?}"));
    builder
}

/// `getStreamedProtoOutput(queryExpression, parser)`: `parseDelimitedFrom` until the end.
// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ProtoOutputFormatterCallbackTest.java:823 ProtoOutputFormatterCallbackTest.getStreamedProtoOutput
fn get_streamed_proto_output<M: JavaMessage>(
    t: &mut AbstractQueryTest,
    options: &CqueryOptions,
    query_expression: &str,
) -> Vec<M> {
    let bytes =
        query_and_get_input_stream(t, options, query_expression, OutputType::DELIMITED_BINARY);
    let mut buf: &[u8] = bytes.as_slice();
    let mut result = Vec::new();
    while !buf.is_empty() {
        result.push(M::decode_length_delimited(&mut buf).expect("a delimited message"));
    }
    result
}

/// A copy of `m` whose repeated fields, at every depth, are in one canonical order (each
/// element compared by its own canonical form), so that two messages are equal ignoring the
/// order of repeated fields iff their canonical copies are equal.
fn canonical(m: &DynamicMessage) -> DynamicMessage {
    fn canonical_value(v: &Value) -> Value {
        match v {
            Value::Message(m) => Value::Message(canonical(m)),
            other => other.clone(),
        }
    }
    fn sort_key(v: &Value) -> Vec<u8> {
        match v {
            Value::Message(m) => m.to_byte_array(),
            other => format!("{other:?}").into_bytes(),
        }
    }
    let mut out = DynamicMessage::new(m.get_descriptor_for_type());
    for (field, values) in m.get_all_fields() {
        let mut values: Vec<Value> = values.iter().map(canonical_value).collect();
        if field.is_repeated() {
            values.sort_by_key(sort_key);
            for v in values {
                out.add_repeated_field(field, v);
            }
        } else {
            out.set_field(field, values.remove(0));
        }
    }
    out
}

/// `assertThat(actual).ignoringRepeatedFieldOrder().isEqualTo(expected)`.
fn assert_equal_ignoring_repeated_field_order<M: JavaMessage + std::fmt::Debug>(
    actual: &M,
    expected: &M,
) {
    let a = canonical(&DynamicMessage::from_message(actual));
    let e = canonical(&DynamicMessage::from_message(expected));
    assert!(
        a.java_equals(&e),
        "not equal ignoring repeated field order:\nactual: {actual:?}\nexpected: {expected:?}"
    );
}

/// The `my_rule` of the two tests: `deps` as a label list of any file.
const LASAGNA_BUILD: &str = r#"my_rule(
    name = "my_rule",
    deps = [
        "lasagna.java",
        "naps.java",
    ],
)
"#;

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ProtoOutputFormatterCallbackTest.java:713 ProtoOutputFormatterCallbackTest.testAllOutputFormatsEquivalentToProtoOutput
#[test]
fn test_all_output_formats_equivalent_to_proto_output() {
    let (mut t, options) = set_up();
    let builder = t.set_rule_class_providers(vec![deps_rule()]);
    t.helper.use_rule_class_provider(builder.build());
    t.write_file("test/BUILD", &[LASAGNA_BUILD]);

    t.helper.set_query_settings(&[Setting::NoImplicitDeps]);
    let proto_output: CqueryResult = get_proto_output(&mut t, &options, "//test:*");
    let textproto_output: CqueryResult =
        get_proto_from_textproto_output(&mut t, &options, "//test:*");
    let jsonproto_output: CqueryResult =
        get_proto_from_jsonproto_output(&mut t, &options, "//test:*");
    let streamed_proto_output: Vec<CqueryResult> =
        get_streamed_proto_output(&mut t, &options, "//test:*");
    let mut combined_streamed_proto = CqueryResult::default();
    for result in streamed_proto_output {
        if !result.results.is_empty() {
            combined_streamed_proto.results.extend(result.results);
        }
        if !result.configurations.is_empty() {
            combined_streamed_proto
                .configurations
                .extend(result.configurations);
        }
    }

    // Java: :760-764, assertThat(...).ignoringRepeatedFieldOrder().isEqualTo(protoOutput)
    assert_equal_ignoring_repeated_field_order(&textproto_output, &proto_output);
    assert_equal_ignoring_repeated_field_order(&jsonproto_output, &proto_output);
    assert_equal_ignoring_repeated_field_order(&combined_streamed_proto, &proto_output);
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/ProtoOutputFormatterCallbackTest.java:766 ProtoOutputFormatterCallbackTest.testAllOutputFormatsEquivalentToProtoOutput_noIncludeConfigurations
#[test]
fn test_all_output_formats_equivalent_to_proto_output_no_include_configurations() {
    use blaze_protos::blaze_query::QueryResult;
    let (mut t, mut options) = set_up();
    options.proto_include_configurations = false;
    let builder = t.set_rule_class_providers(vec![deps_rule()]);
    t.helper.use_rule_class_provider(builder.build());
    t.write_file("test/BUILD", &[LASAGNA_BUILD]);

    t.helper.set_query_settings(&[Setting::NoImplicitDeps]);
    let proto_output = QueryResult::decode(
        query_and_get_input_stream(&mut t, &options, "//test:*", OutputType::BINARY).as_slice(),
    )
    .expect("a QueryResult");
    let textproto_output: QueryResult =
        get_proto_from_textproto_output(&mut t, &options, "//test:*");
    let jsonproto_output: QueryResult =
        get_proto_from_jsonproto_output(&mut t, &options, "//test:*");
    let streamed_proto_output: Vec<QueryResult> =
        get_streamed_proto_output(&mut t, &options, "//test:*");
    let mut combined_streamed_proto = QueryResult::default();
    for result in streamed_proto_output {
        if !result.target.is_empty() {
            combined_streamed_proto.target.extend(result.target);
        }
    }

    // Java: :806-810, assertThat(...).ignoringRepeatedFieldOrder().isEqualTo(protoOutput)
    assert_equal_ignoring_repeated_field_order(&textproto_output, &proto_output);
    assert_equal_ignoring_repeated_field_order(&jsonproto_output, &proto_output);
    assert_equal_ignoring_repeated_field_order(&combined_streamed_proto, &proto_output);
}
