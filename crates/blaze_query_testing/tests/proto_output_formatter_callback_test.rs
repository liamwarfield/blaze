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
            OutputType::BINARY,
            LabelPrinter::legacy(),
            executor.get_digest_function(),
        );
        env.evaluate_query(&expression, &callback)
            .unwrap_or_else(|e| panic!("evaluateQuery threw: {e:?}"));
    }
    let bytes = out.borrow().clone();
    CqueryResult::decode(bytes.as_slice()).expect("a CqueryResult")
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
