//! Java's `BuildOutputFormatterCallbackTest`
//! (src/test/java/com/google/devtools/build/lib/query2/cquery/BuildOutputFormatterCallbackTest.java).
//!
//! Every test runs after `setUpCqueryOptions`, which installs the native mock rule `my_rule`
//! with `helper.useRuleClassProvider(setRuleClassProviders(...))`. The inherited
//! `AbstractQueryTest` and `PostAnalysisQueryTest` tests run in
//! `configured_target_query_semantics_test.rs`.

mod common;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use blaze_cquery::cquery::build_output_formatter_callback::BuildOutputFormatterCallback;
use blaze_cquery::cquery::cquery_threadsafe_callback::CqueryThreadsafeCallback;
use blaze_optdefs::command::aspect_resolver::AspectResolverMode;
use blaze_optdefs::command::cquery_options::CqueryOptions;
use blaze_packages::target::LabelPrinter;
use blaze_packages::types::{FileTypeSet, Type};
use blaze_query_engine::Setting;
use blaze_query_testing::{EnvironmentKind, collect_target_patterns_with_default_functions};
use blaze_sky_top::testing::test_rule_class_provider::{MockRule, attribute};
use common::{AbstractQueryTest, Suite};

/// `new CqueryOptions()` with `aspectDeps = OFF`: Java's fields at their zero values (see
/// `java_new_cquery_options` in proto_output_formatter_callback_test.rs).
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

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/BuildOutputFormatterCallbackTest.java:51 BuildOutputFormatterCallbackTest.simpleRule
fn simple_rule() -> MockRule {
    MockRule::new(|| {
        MockRule::define_custom(
            "my_rule",
            Arc::new(|builder, _env| {
                builder
                    .add(&attribute("deps", Type::LabelList, |a| {
                        a.allowed_file_types(FileTypeSet::AnyFile);
                    }))
                    .add(&blaze_packages::attribute::attr("out", Type::Output));
            }),
        )
    })
}

/// The fixture: `setUpCqueryOptions` (`@Before`).
// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/BuildOutputFormatterCallbackTest.java:61 BuildOutputFormatterCallbackTest.setUpCqueryOptions
fn set_up() -> (AbstractQueryTest, CqueryOptions) {
    let mut t = AbstractQueryTest::new(Suite::Cquery);
    let mut options = java_new_cquery_options();
    // options.aspectDeps impacts how proto and similar output formatters output aspect results.
    // Setting.INCLUDE_ASPECTS impacts whether or not aspect dependencies are included when
    // following target deps. See CommonQueryOptions for further flag details.
    options.aspect_deps = AspectResolverMode::OFF;
    t.helper.set_query_settings(&[Setting::IncludeAspects]);
    let builder = t.set_rule_class_providers(vec![simple_rule()]);
    t.helper.use_rule_class_provider(builder.build());
    (t, options)
}

/// `getOutput(queryExpression)`: the BUILD output, split on newlines as Java's `String.split`
/// (trailing empty strings removed; an empty output is one empty string).
// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/BuildOutputFormatterCallbackTest.java:74 BuildOutputFormatterCallbackTest.getOutput
fn get_output(
    t: &mut AbstractQueryTest,
    options: &CqueryOptions,
    query_expression: &str,
) -> Vec<String> {
    let target_pattern_set =
        collect_target_patterns_with_default_functions(EnvironmentKind::Cquery, query_expression);
    t.helper.set_query_settings(&[Setting::NoImplicitDeps]);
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
        let callback = BuildOutputFormatterCallback::new(
            CqueryThreadsafeCallback::new(
                reporter,
                options,
                Some(out.clone()),
                executor,
                &env,
                /* uniquify_results= */ false,
            ),
            LabelPrinter::legacy(),
        );
        env.evaluate_query(&expression, &callback)
            .unwrap_or_else(|e| panic!("evaluateQuery threw: {e:?}"));
    }
    let output = String::from_utf8(out.borrow().clone()).expect("UTF-8 output");
    let mut lines: Vec<String> = output.split('\n').map(str::to_owned).collect();
    while lines.len() > 1 && lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines
}

/// The expected lines with Java's `/workspace` replaced by this test's workspace.
fn ws(t: &AbstractQueryTest, lines: &[&str]) -> Vec<String> {
    lines.iter().map(|l| t.helper.t.ws(l)).collect()
}

const MY_RULE_WITH_SELECT: &str = "my_rule(
  name = 'my_rule',
  deps = select({
    ':garfield': ['lasagna.java', 'naps.java'],
    '//conditions:default': ['mondays.java']
  })
)
config_setting(
  name = 'garfield',
  values = {'foo': 'cat'}
)
";

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/BuildOutputFormatterCallbackTest.java:96 BuildOutputFormatterCallbackTest.selectInAttribute
#[test]
fn select_in_attribute() {
    let (mut t, options) = set_up();
    t.write_file("test/BUILD", &[MY_RULE_WITH_SELECT]);

    t.helper.use_configuration(&["--foo=cat"]);
    let expected = ws(
        &t,
        &[
            "# /workspace/test/BUILD:1:8",
            "my_rule(",
            "  name = \"my_rule\",",
            "  deps = [\"//test:lasagna.java\", \"//test:naps.java\"],",
            ")",
            "# Rule my_rule instantiated at (most recent call last):",
            "#   /workspace/test/BUILD:1:8 in <toplevel>",
        ],
    );
    assert_eq!(get_output(&mut t, &options, "//test:my_rule"), expected);

    t.helper.use_configuration(&["--foo=hound"]);
    let expected = ws(
        &t,
        &[
            "# /workspace/test/BUILD:1:8",
            "my_rule(",
            "  name = \"my_rule\",",
            "  deps = [\"//test:mondays.java\"],",
            ")",
            "# Rule my_rule instantiated at (most recent call last):",
            "#   /workspace/test/BUILD:1:8 in <toplevel>",
        ],
    );
    assert_eq!(get_output(&mut t, &options, "//test:my_rule"), expected);
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/BuildOutputFormatterCallbackTest.java:139 BuildOutputFormatterCallbackTest.alias
#[test]
fn alias() {
    let (mut t, options) = set_up();
    t.write_file(
        "test/BUILD",
        &[&format!(
            "{MY_RULE_WITH_SELECT}alias(
  name = 'my_alias',
  actual = ':my_rule'
)
# Rule my_alias instantiated at (most recent call last):
#   /workspace/test/BUILD:12:6 in <toplevel>
"
        )],
    );

    let expected = ws(
        &t,
        &[
            "# /workspace/test/BUILD:12:6",
            "alias(",
            "  name = \"my_alias\",",
            "  actual = \"//test:my_rule\",",
            ")",
            "# Rule my_alias instantiated at (most recent call last):",
            "#   /workspace/test/BUILD:12:6 in <toplevel>",
        ],
    );
    assert_eq!(get_output(&mut t, &options, "//test:my_alias"), expected);
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/BuildOutputFormatterCallbackTest.java:175 BuildOutputFormatterCallbackTest.aliasWithSelect
#[test]
fn alias_with_select() {
    let (mut t, options) = set_up();
    t.write_file(
        "test/BUILD",
        &["my_rule(
  name = 'my_first_rule',
  deps = ['penne.java'],
)
my_rule(
  name = 'my_second_rule',
  deps = ['linguini.java'],
)
config_setting(
  name = 'garfield',
  values = {'foo': 'cat'}
)
alias(
  name = 'my_alias',
  actual = select({
    ':garfield': ':my_first_rule',
    '//conditions:default': ':my_second_rule'
  })
)
"],
    );

    t.helper.use_configuration(&["--foo=cat"]);
    let expected = ws(
        &t,
        &[
            "# /workspace/test/BUILD:13:6",
            "alias(",
            "  name = \"my_alias\",",
            "  actual = \"//test:my_first_rule\",",
            ")",
            "# Rule my_alias instantiated at (most recent call last):",
            "#   /workspace/test/BUILD:13:6 in <toplevel>",
        ],
    );
    assert_eq!(get_output(&mut t, &options, "//test:my_alias"), expected);

    t.helper.use_configuration(&["--foo=hound"]);
    let expected = ws(
        &t,
        &[
            "# /workspace/test/BUILD:13:6",
            "alias(",
            "  name = \"my_alias\",",
            "  actual = \"//test:my_second_rule\",",
            ")",
            "# Rule my_alias instantiated at (most recent call last):",
            "#   /workspace/test/BUILD:13:6 in <toplevel>",
        ],
    );
    assert_eq!(get_output(&mut t, &options, "//test:my_alias"), expected);
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/BuildOutputFormatterCallbackTest.java:226 BuildOutputFormatterCallbackTest.sourceFile
#[test]
fn source_file() {
    let (mut t, options) = set_up();
    t.write_file("test/BUILD", &[MY_RULE_WITH_SELECT]);

    assert_eq!(
        get_output(&mut t, &options, "//test:lasagna.java"),
        vec![String::new()]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/cquery/BuildOutputFormatterCallbackTest.java:247 BuildOutputFormatterCallbackTest.outputFile
#[test]
fn output_file() {
    let (mut t, options) = set_up();
    t.write_file(
        "test/BUILD",
        &["my_rule(
  name = 'my_rule',
  deps = select({
    ':garfield': ['lasagna.java', 'naps.java'],
    '//conditions:default': ['mondays.java']
  }),
  out = 'output.txt'
)
config_setting(
  name = 'garfield',
  values = {'foo': 'cat'}
)
"],
    );

    t.helper.use_configuration(&["--foo=cat"]);
    let expected = ws(
        &t,
        &[
            "# /workspace/test/BUILD:1:8",
            "my_rule(",
            "  name = \"my_rule\",",
            "  deps = [\"//test:lasagna.java\", \"//test:naps.java\"],",
            "  out = \"//test:output.txt\",",
            ")",
            "# Rule my_rule instantiated at (most recent call last):",
            "#   /workspace/test/BUILD:1:8 in <toplevel>",
        ],
    );
    assert_eq!(get_output(&mut t, &options, "//test:output.txt"), expected);

    t.helper.use_configuration(&["--foo=hound"]);
    let expected = ws(
        &t,
        &[
            "# /workspace/test/BUILD:1:8",
            "my_rule(",
            "  name = \"my_rule\",",
            "  deps = [\"//test:mondays.java\"],",
            "  out = \"//test:output.txt\",",
            ")",
            "# Rule my_rule instantiated at (most recent call last):",
            "#   /workspace/test/BUILD:1:8 in <toplevel>",
        ],
    );
    assert_eq!(get_output(&mut t, &options, "//test:output.txt"), expected);
}
