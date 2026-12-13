//! The tests of Java's `PostAnalysisQueryTest` (generic over the cquery and aquery suites).
//!
//! Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java

use super::*;

#[allow(unused_imports)]
use blaze_query_engine::Setting;

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:278 PostAnalysisQueryTest.testImplicitDepsOnOutputFile
pub fn test_implicit_deps_on_output_file(t: &mut AbstractQueryTest) {
    t.write_file(
        "test/BUILD",
        &[r#"load(":defs.bzl", "my_dep", "my_rule")
my_rule(
    name = "buildme",
    explicit_deps = [":explicit_dep"],
    output = "foo.out",
)
my_dep(name = "explicit_dep")
my_dep(name = "implicit_dep")
"#],
    );
    t.write_file(
        "test/defs.bzl",
        &[r#"my_dep = rule(
    implementation = lambda ctx: [],
    attrs = {},
)

def _impl(ctx):
    ctx.actions.write(ctx.outputs.output, "hello!")

my_rule = rule(
    implementation = _impl,
    attrs = {
        "output": attr.output(),
        "explicit_deps": attr.label_list(),
        "_implicit_deps": attr.label_list(default = ["//test:implicit_dep"]),
    },
)
"#],
    );
    t.helper.set_query_settings(&[]);
    assert!(
        t.eval_to_list_of_strings("deps(//test:foo.out)")
            .contains(&String::from("//test:foo.out")),
        "{:?}",
        t.eval_to_list_of_strings("deps(//test:foo.out)")
    );
    assert!(
        t.eval_to_list_of_strings("deps(//test:foo.out)")
            .contains(&String::from("//test:buildme")),
        "{:?}",
        t.eval_to_list_of_strings("deps(//test:foo.out)")
    );
    assert!(
        t.eval_to_list_of_strings("deps(//test:foo.out)")
            .contains(&String::from("//test:explicit_dep")),
        "{:?}",
        t.eval_to_list_of_strings("deps(//test:foo.out)")
    );
    assert!(
        t.eval_to_list_of_strings("deps(//test:foo.out)")
            .contains(&String::from("//test:implicit_dep")),
        "{:?}",
        t.eval_to_list_of_strings("deps(//test:foo.out)")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:876 PostAnalysisQueryTest.testNonIdempotentRuleTransition
pub fn test_non_idempotent_rule_transition(t: &mut AbstractQueryTest) {
    t.write_file(
        "test/defs.bzl",
        &[r#"StringSettingInfo = provider(fields = ["value"])

def _string_impl(ctx):
    return StringSettingInfo(value = ctx.build_setting_value)

string_setting = rule(
    implementation = _string_impl,
    build_setting = config.string(),
)

def _transition_impl(settings, attr):
    return {
        k: v + "-transitioned"
        for k, v in settings.items()
    }

_transition = transition(
    implementation = _transition_impl,
    inputs = ["//test:string_setting"],
    outputs = ["//test:string_setting"],
)

def _custom_rule_impl(ctx):
    out = ctx.actions.declare_file(ctx.attr.name)
    ctx.actions.write(out, ctx.attr._string_setting[StringSettingInfo].value)
    return [DefaultInfo(files = depset([out]))]

custom_rule = rule(
    cfg = _transition,
    implementation = _custom_rule_impl,
    attrs = {
        "_string_setting": attr.label(default = "//test:string_setting"),
    },
 )
"#],
    );
    t.write_file(
        "test/BUILD",
        &[r#"load(":defs.bzl", "custom_rule", "string_setting")

string_setting(
    name = "string_setting",
    build_setting_default = "default",
)

custom_rule(name = "custom_rule_name")
"#],
    );
    let output = t.eval_to_list_of_strings("//test:custom_rule_name");
    assert_eq!(output.len(), 1, "{:?}", output);
}

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:933 PostAnalysisQueryTest.testNonIdempotentRuleTransition_transitionedConfigIsAlsoToplevel
pub fn test_non_idempotent_rule_transition_transitioned_config_is_also_toplevel(
    t: &mut AbstractQueryTest,
) {
    t.write_file(
        "test/defs.bzl",
        &[r#"StringSettingInfo = provider(fields = ["value"])

def _string_impl(ctx):
    return StringSettingInfo(value = ctx.build_setting_value)

string_setting = rule(
    implementation = _string_impl,
    build_setting = config.string(),
)

def _transition_impl(settings, attr):
    return {
        k: v + "-transitioned"
        for k, v in settings.items()
    }

_transition = transition(
    implementation = _transition_impl,
    inputs = ["//test:string_setting"],
    outputs = ["//test:string_setting"],
)

def _custom_rule_impl(ctx):
    out = ctx.actions.declare_file(ctx.attr.name)
    ctx.actions.write(out, ctx.attr._string_setting[StringSettingInfo].value)
    return [DefaultInfo(files = depset([out]))]

custom_rule = rule(
    cfg = _transition,
    implementation = _custom_rule_impl,
    attrs = {
        "_string_setting": attr.label(default = "//test:string_setting"),
    },
 )

def _wrapper_impl(_):
    pass

wrapper = rule(
    implementation = _wrapper_impl,
    attrs = {
        "dep": attr.label(
            cfg = _transition,
        ),
    },
)
"#],
    );
    t.write_file(
        "test/BUILD",
        &[
            r#"load(":defs.bzl", "custom_rule", "string_setting", "wrapper")

string_setting(
    name = "string_setting",
    build_setting_default = "default",
)

custom_rule(name = "custom_rule_name")

wrapper(
    name = "wrapper_name",
    dep = ":custom_rule_name",
)
"#,
        ],
    );
    let output = t.eval_to_list_of_strings("//test:all intersect //test:custom_rule_name");
    assert_eq!(output.len(), 1, "{:?}", output);
}

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:1030 PostAnalysisQueryTest.labelPointsToMultipleConfiguredTargets
pub fn label_points_to_multiple_configured_targets(_t: &mut AbstractQueryTest) {}

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:1090 PostAnalysisQueryTest.testGenqueryScope
pub fn test_genquery_scope(t: &mut AbstractQueryTest) {
    t.run_genquery_scope_test(true);
}

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:1101 PostAnalysisQueryTest.testEqualityOfOrderedThreadSafeImmutableSet
pub fn test_equality_of_ordered_thread_safe_immutable_set(_t: &mut AbstractQueryTest) {}

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:1303 PostAnalysisQueryTest.testWildcardsDontLoadUnnecessaryPackages
pub fn test_wildcards_dont_load_unnecessary_packages(_t: &mut AbstractQueryTest) {}

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:1307 PostAnalysisQueryTest.boundedDepsWithError
pub fn bounded_deps_with_error(_t: &mut AbstractQueryTest) {}

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:1312 PostAnalysisQueryTest.testGraphOrderOfWildcards
pub fn test_graph_order_of_wildcards(_t: &mut AbstractQueryTest) {}

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:1318 PostAnalysisQueryTest.testVisibleWithNonPackageGroupVisibility
pub fn test_visible_with_non_package_group_visibility(_t: &mut AbstractQueryTest) {}

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:1324 PostAnalysisQueryTest.testVisibleWithPackageGroupWithNonPackageGroupIncludes
pub fn test_visible_with_package_group_with_non_package_group_includes(_t: &mut AbstractQueryTest) {
}

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:1329 PostAnalysisQueryTest.testNodepDeps_false
pub fn test_nodep_deps_false(_t: &mut AbstractQueryTest) {}

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:1334 PostAnalysisQueryTest.testDefaultVisibilityReturnedInDeps_nonEmptyDependencyFilter
pub fn test_default_visibility_returned_in_deps_non_empty_dependency_filter(
    _t: &mut AbstractQueryTest,
) {
}

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:157 PostAnalysisQueryTest.testTargetLiteralWithMissingTargets
pub fn test_target_literal_with_missing_targets(t: &mut AbstractQueryTest) {
    t.helper.turn_off_fail_fast();
    // assertThrows(TargetParsingException.class, super::testTargetLiteralWithMissingTargets):
    // the super test throws from its evalThrows("//a:b", false).
    t.write_file("a/BUILD", &[]);
    let e = t.eval_throws_target_parsing_exception("//a:b");
    let expected = format!(
        "no such target '//a:b': target 'b' not declared in package 'a' defined by {}/a/BUILD",
        t.helper.get_root_directory().get_path_string()
    );
    assert_eq!(e.message, expected);
    assert_eq!(
        package_loading_code(&e.failure_detail),
        Some(blaze_protos::failure_details::package_loading::Code::TargetMissing as i32)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:175 PostAnalysisQueryTest.testBadTargetLiterals
pub fn test_bad_target_literals(t: &mut AbstractQueryTest) {
    t.helper.turn_off_fail_fast();
    // assertThrows(TargetParsingException.class, super::testBadTargetLiterals): the super test
    // throws from its evalThrows("bad:*:*", false).
    let e = t.eval_throws_target_parsing_exception("bad:*:*");
    t.check_resultof_bad_target_literals(e.message, e.failure_detail);
}

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:236 PostAnalysisQueryTest.testNoImplicitDepsOnOutputFile
pub fn test_no_implicit_deps_on_output_file(t: &mut AbstractQueryTest) {
    t.write_file(
        "test/BUILD",
        &[r#"load(":defs.bzl", "my_dep", "my_rule")
my_rule(
    name = "buildme",
    explicit_deps = [":explicit_dep"],
    output = "foo.out",
)
my_dep(name = "explicit_dep")
my_dep(name = "implicit_dep")
"#],
    );

    t.write_file(
        "test/defs.bzl",
        &[r#"my_dep = rule(
    implementation = lambda ctx: [],
    attrs = {},
)

def _impl(ctx):
    ctx.actions.write(ctx.outputs.output, "hello!")

my_rule = rule(
    implementation = _impl,
    attrs = {
        "output": attr.output(),
        "explicit_deps": attr.label_list(),
        "_implicit_deps": attr.label_list(default = ["//test:implicit_dep"]),
    },
)
"#],
    );

    t.helper.set_query_settings(&[Setting::NoImplicitDeps]);
    let deps = t.eval_to_list_of_strings("deps(//test:foo.out)");
    for label in ["//test:foo.out", "//test:buildme", "//test:explicit_dep"] {
        assert!(deps.contains(&label.to_owned()), "{label} not in {deps:?}");
    }
    let deps = t.eval_to_list_of_strings("deps(//test:foo.out)");
    assert!(
        !deps.contains(&"//test:implicit_dep".to_owned()),
        "{deps:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:406 PostAnalysisQueryTest.testNoImplicitDeps_starlark_toolchains
pub fn test_no_implicit_deps_starlark_toolchains(t: &mut AbstractQueryTest) {
    t.write_simple_toolchain();
    t.write_file(
        "test/rule/rule.bzl",
        &["def _impl(ctx):
    return []

implicit_toolchain_deps_rule = rule(
    implementation = _impl,
    toolchains = [\"//test:toolchain_type\"],
)
"],
    );
    t.write_file(
        "test/rule/BUILD",
        &["load(\":rule.bzl\", \"implicit_toolchain_deps_rule\")

implicit_toolchain_deps_rule(
    name = \"my_rule\",
)
"],
    );
    t.helper
        .use_configuration(&["--extra_toolchains=//test:toolchain"]);

    let implicits = "//test:toolchain_impl";
    let explicits = "//test/rule:my_rule";

    // Check for implicit toolchain dependencies
    let deps = t.eval_to_list_of_strings("deps(//test/rule:my_rule)");
    for label in [explicits, implicits] {
        assert!(deps.contains(&label.to_owned()), "{label} not in {deps:?}");
    }

    t.helper.set_query_settings(&[Setting::NoImplicitDeps]);
    let filtered_deps = t.eval_to_list_of_strings("deps(//test/rule:my_rule)");
    assert!(
        filtered_deps.contains(&explicits.to_owned()),
        "{filtered_deps:?}"
    );
    assert!(
        !filtered_deps.contains(&implicits.to_owned()),
        "{filtered_deps:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:444 PostAnalysisQueryTest.testNoImplicitDeps_cc_toolchains
pub fn test_no_implicit_deps_cc_toolchains(t: &mut AbstractQueryTest) {
    t.write_file(
        "test/toolchain/toolchain_config.bzl",
        &["load(\"@rules_cc//cc/toolchains:cc_toolchain_config_info.bzl\", \"CcToolchainConfigInfo\")
load(\"@rules_cc//cc/common:cc_common.bzl\", \"cc_common\")
def _impl(ctx):
    return cc_common.create_cc_toolchain_config_info(
        ctx = ctx,
        toolchain_identifier = \"mock-llvm-toolchain-k8\",
        host_system_name = \"mock-system-name-for-k8\",
        target_system_name = \"mock-target-system-name-for-k8\",
        target_cpu = \"k8\",
        target_libc = \"mock-libc-for-k8\",
        compiler = \"mock-compiler-for-k8\",
        abi_libc_version = \"mock-abi-libc-for-k8\",
        abi_version = \"mock-abi-version-for-k8\",
    )

cc_toolchain_config = rule(
    implementation = _impl,
    attrs = {},
    provides = [CcToolchainConfigInfo],
)
"],
    );
    t.write_file(
        "test/toolchain/BUILD",
        &[
            "load('@rules_cc//cc/toolchains:cc_toolchain.bzl', 'cc_toolchain')",
            "load(':toolchain_config.bzl', 'cc_toolchain_config')",
            "cc_toolchain_config(name = 'some-cc-toolchain-config')",
            "filegroup(name = 'nothing', srcs = [])",
            "cc_toolchain(",
            "    name = 'some_cc_toolchain_impl',",
            "    all_files = ':nothing',",
            "    as_files = ':nothing',",
            "    compiler_files = ':nothing',",
            "    dwp_files = ':nothing',",
            "    linker_files = ':nothing',",
            "    objcopy_files = ':nothing',",
            "    strip_files = ':nothing',",
            "    toolchain_config = ':some-cc-toolchain-config',",
            ")",
            "toolchain(",
            "    name = 'some_cc_toolchain',",
            "    toolchain = ':some_cc_toolchain_impl',",
            // TestConstants.TOOLS_REPOSITORY
            "    toolchain_type = '@bazel_tools//tools/cpp:toolchain_type',",
            ")",
        ],
    );
    t.write_file(
        "test/BUILD",
        &["load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")
cc_library(
    name = \"my_rule\",
    srcs = [\"whatever.cpp\"],
)
"],
    );
    t.helper
        .use_configuration(&["--extra_toolchains=//test/toolchain:some_cc_toolchain"]);

    let implicits = "//test/toolchain:some_cc_toolchain_impl";
    let explicits = "//test:my_rule";

    // Check for implicit toolchain dependencies
    let deps = t.eval_to_list_of_strings("deps(//test:my_rule)");
    let expected = t.eval_to_list_of_strings(&format!("{explicits}+{implicits}+{PLATFORM_LABEL}"));
    // containsAtLeastElementsIn(unique(...))
    for label in expected {
        assert!(deps.contains(&label), "{label} not in {deps:?}");
    }

    t.helper.set_query_settings(&[Setting::NoImplicitDeps]);
    let filtered_deps = t.eval_to_list_of_strings("deps(//test:my_rule)");
    assert!(
        filtered_deps.contains(&explicits.to_owned()),
        "{filtered_deps:?}"
    );
    assert!(
        !filtered_deps.contains(&implicits.to_owned()),
        "{filtered_deps:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:548 PostAnalysisQueryTest.testNoImplicitDepsFromAutoExecGroups_autoExecGroupsEnabled
pub fn test_no_implicit_deps_from_auto_exec_groups_auto_exec_groups_enabled(
    t: &mut AbstractQueryTest,
) {
    t.write_simple_toolchain();
    t.write_file(
        "test/aeg/defs.bzl",
        &["def _impl(ctx):
    return []

custom_rule = rule(
    implementation = _impl,
    toolchains = [\"//test:toolchain_type\"],
)
"],
    );
    t.write_file(
        "test/aeg/BUILD",
        &["load(\"//test/aeg:defs.bzl\", \"custom_rule\")

custom_rule(name = \"custom_rule_name\")
"],
    );
    t.helper.use_configuration(&[
        "--incompatible_auto_exec_groups",
        "--extra_toolchains=//test:all",
    ]);

    let implicits = "//test:toolchain_impl";
    let explicits = "//test/aeg:custom_rule_name";

    // Check for implicit toolchain dependencies
    let deps = t.eval_to_list_of_strings("deps(//test/aeg:custom_rule_name)");
    for label in [explicits, implicits] {
        assert!(deps.contains(&label.to_owned()), "{label} not in {deps:?}");
    }

    t.helper.set_query_settings(&[Setting::NoImplicitDeps]);
    let filtered_deps = t.eval_to_list_of_strings("deps(//test/aeg:custom_rule_name)");
    assert!(
        filtered_deps.contains(&explicits.to_owned()),
        "{filtered_deps:?}"
    );
    assert!(
        !filtered_deps.contains(&implicits.to_owned()),
        "{filtered_deps:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:586 PostAnalysisQueryTest.testNoImplicitDepsFromCustomExecGroups_autoExecGroupsEnabled
pub fn test_no_implicit_deps_from_custom_exec_groups_auto_exec_groups_enabled(
    t: &mut AbstractQueryTest,
) {
    t.write_simple_toolchain();
    t.write_file(
        "test/aeg/defs.bzl",
        &["def _impl(ctx):
    return []

custom_rule = rule(
    implementation = _impl,
    exec_groups = {
        \"custom_exec_group\": exec_group(
            toolchains = [\"//test:toolchain_type\"],
        ),
    },
)
"],
    );
    t.write_file(
        "test/aeg/BUILD",
        &["load(\"//test/aeg:defs.bzl\", \"custom_rule\")

custom_rule(name = \"custom_rule_name\")
"],
    );
    t.helper.use_configuration(&[
        "--incompatible_auto_exec_groups",
        "--extra_toolchains=//test:all",
    ]);

    let implicits = "//test:toolchain_impl";
    let explicits = "//test/aeg:custom_rule_name";

    // Check for implicit toolchain dependencies
    let deps = t.eval_to_list_of_strings("deps(//test/aeg:custom_rule_name)");
    for label in [explicits, implicits] {
        assert!(deps.contains(&label.to_owned()), "{label} not in {deps:?}");
    }

    t.helper.set_query_settings(&[Setting::NoImplicitDeps]);
    let filtered_deps = t.eval_to_list_of_strings("deps(//test/aeg:custom_rule_name)");
    assert!(
        filtered_deps.contains(&explicits.to_owned()),
        "{filtered_deps:?}"
    );
    assert!(
        !filtered_deps.contains(&implicits.to_owned()),
        "{filtered_deps:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:667 PostAnalysisQueryTest.testLet
pub fn test_let(t: &mut AbstractQueryTest) {
    t.helper.set_whole_test_universe_scope("//a,//b,//c,//d");
    abstract_query_tests::test_let(t);
}

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:674 PostAnalysisQueryTest.testSet
pub fn test_set(t: &mut AbstractQueryTest) {
    t.helper
        .set_whole_test_universe_scope("//a:*,//b:*,//c:*,//d:*");
    abstract_query_tests::test_set(t);
}

// ---------------------------------------------------------------------------------------------
// Tests on native mock rules (`helper.useRuleClassProvider(setRuleClassProviders(...))`).
// ---------------------------------------------------------------------------------------------

use std::sync::Arc;

use blaze_cmdline::Label;
use blaze_packages::attribute::AttributeMap;
use blaze_packages::attribute::computed_default::ComputedDefault;
use blaze_packages::rule_class::ToolchainTypeRequirement;
use blaze_packages::types::{AttrValue, FileTypeSet, Type};
use blaze_protos::failure_details::{configurable_query, failure_detail};
use blaze_sky_top::testing::test_rule_class_provider::{MockRule, attribute};

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:1336 PostAnalysisQueryTest.assertConfigurableQueryCode
pub(crate) fn assert_configurable_query_code(
    failure_detail: &FailureDetail,
    code: configurable_query::Code,
) {
    let actual = match &failure_detail.category {
        Some(failure_detail::Category::ConfigurableQuery(c)) => c.code,
        // FailureDetail.getConfigurableQuery() of another category is the default instance.
        _ => 0,
    };
    assert_eq!(actual, code as i32, "{failure_detail:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:1340 PostAnalysisQueryTest.unique
fn unique(list: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    list.into_iter()
        .filter(|s| seen.insert(s.clone()))
        .collect()
}

fn assert_contains_at_least(actual: &[String], expected: &[String]) {
    for e in expected {
        assert!(actual.contains(e), "{actual:?} does not contain {e}");
    }
}

/// `attr("dep", LABEL).allowedFileTypes(FileTypeSet.ANY_FILE)`.
fn any_file_dep() -> blaze_packages::attribute::AttributeBuilder {
    attribute("dep", Type::Label, |a| {
        a.allowed_file_types(FileTypeSet::AnyFile);
    })
}

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:185 PostAnalysisQueryTest.testNoImplicitDeps
pub fn test_no_implicit_deps(t: &mut AbstractQueryTest) {
    let rule_with_implicit_deps = MockRule::new(|| {
        let latebound = Label::parse_canonical_unchecked("//test:latebound");
        MockRule::define(
            "implicit_deps_rule",
            vec![
                attribute("explicit", Type::Label, |a| {
                    a.allowed_file_types(FileTypeSet::AnyFile);
                }),
                attribute("explicit_with_default", Type::Label, |a| {
                    a.value(Some(AttrValue::Label(Label::parse_canonical_unchecked(
                        "//test:explicit_with_default",
                    ))))
                    .allowed_file_types(FileTypeSet::AnyFile);
                }),
                attribute("$implicit", Type::Label, |a| {
                    a.value(Some(AttrValue::Label(Label::parse_canonical_unchecked(
                        "//test:implicit",
                    ))));
                }),
                attribute(":latebound", Type::Label, move |a| {
                    // Attribute.LateBoundDefault.fromConstantForTesting(//test:latebound)
                    // Java: com/google/devtools/build/lib/packages/Attribute.java:1637 Attribute.LateBoundDefault.fromConstantForTesting
                    let latebound = latebound.clone();
                    a.value_late_bound(Arc::new(
                        blaze_packages::attribute::computed_default::LateBoundDefault::new(
                            None,
                            Arc::new(move |_| Some(AttrValue::Label(latebound.clone()))),
                            blaze_packages::attribute::computed_default::LateBoundDefaultKind::Label,
                        )
                        .with_resolver_name("LateBoundDefault.fromConstantForTesting"),
                    ));
                }),
            ],
        )
    });
    let builder = t.set_rule_class_providers(vec![rule_with_implicit_deps]);
    t.helper.use_rule_class_provider(builder.build());

    t.write_file(
        "test/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
implicit_deps_rule(
    name = "my_rule",
    explicit = ":explicit",
    explicit_with_default = ":explicit_with_default",
)

cc_library(name = "explicit")

cc_library(name = "explicit_with_default")

cc_library(name = "implicit")

cc_library(name = "latebound")
"#],
    );

    let implicits = "//test:implicit + //test:latebound";
    let explicits = "//test:my_rule + //test:explicit + //test:explicit_with_default";

    // Check for implicit dependencies (late bound attributes, implicit attributes, platforms)
    let deps = t.eval_to_list_of_strings("deps(//test:my_rule)");
    let expected =
        unique(t.eval_to_list_of_strings(&format!("{explicits} + {implicits} + {PLATFORM_LABEL}")));
    assert_contains_at_least(&deps, &expected);

    t.helper.set_query_settings(&[Setting::NoImplicitDeps]);
    let deps = t.eval_to_list_of_strings("deps(//test:my_rule)");
    assert_contains_at_least(&deps, &t.eval_to_list_of_strings(explicits));
    let deps = t.eval_to_list_of_strings("deps(//test:my_rule)");
    for implicit in t.eval_to_list_of_strings(implicits) {
        assert!(!deps.contains(&implicit), "{deps:?} contains {implicit}");
    }
}

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:519 PostAnalysisQueryTest.testNoImplicitDeps_platformDeps
pub fn test_no_implicit_deps_platform_deps(t: &mut AbstractQueryTest) {
    let simple_rule = MockRule::new(|| MockRule::define("simple_rule", vec![]));
    let builder = t.set_rule_class_providers(vec![simple_rule]);
    t.helper.use_rule_class_provider(builder.build());

    t.write_file(
        "test/BUILD",
        &[r#"simple_rule(name = "my_rule")

platform(name = "host_platform")

platform(name = "execution_platform")
"#],
    );

    t.helper.use_configuration(&[
        "--host_platform=//test:host_platform",
        "--extra_execution_platforms=//test:execution_platform",
    ]);

    // Check for platform dependencies
    let deps = t.eval_to_list_of_strings("deps(//test:my_rule)");
    let expected =
        unique(t.eval_to_list_of_strings("//test:execution_platform + //test:host_platform"));
    assert_contains_at_least(&deps, &expected);
    t.helper.set_query_settings(&[Setting::NoImplicitDeps]);
    assert_eq!(
        t.eval_to_list_of_strings("deps(//test:my_rule)"),
        vec!["//test:my_rule".to_owned()]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:320 PostAnalysisQueryTest.testNoImplicitDeps_toolchains
pub fn test_no_implicit_deps_toolchains(t: &mut AbstractQueryTest) {
    let rule_with_implicit_deps = MockRule::new(|| {
        MockRule::define_custom(
            "implicit_toolchain_deps_rule",
            Arc::new(|builder, _env| {
                builder.add_toolchain_types([ToolchainTypeRequirement::create(
                    Label::parse_canonical_unchecked("//test:toolchain_type"),
                )]);
            }),
        )
    });
    let builder = t.set_rule_class_providers(vec![rule_with_implicit_deps]);
    t.helper.use_rule_class_provider(builder.build());

    t.write_file(
        "test/toolchain.bzl",
        &[r#"def _impl(ctx):
    toolchain = platform_common.ToolchainInfo()
    return [toolchain]

test_toolchain = rule(
    implementation = _impl,
)
"#],
    );
    t.write_file(
        "test/BUILD",
        &[r#"load(":toolchain.bzl", "test_toolchain")

implicit_toolchain_deps_rule(
    name = "my_rule",
)

toolchain_type(name = "toolchain_type")

toolchain(
    name = "toolchain",
    toolchain = ":toolchain_impl",
    toolchain_type = ":toolchain_type",
)

test_toolchain(name = "toolchain_impl")
"#],
    );
    t.helper
        .use_configuration(&["--extra_toolchains=//test:toolchain"]);

    let implicits = "//test:toolchain_impl";
    let explicits = "//test:my_rule";

    // Check for implicit toolchain dependencies
    let deps = t.eval_to_list_of_strings("deps(//test:my_rule)");
    let expected =
        unique(t.eval_to_list_of_strings(&format!("{explicits}+{implicits}+{PLATFORM_LABEL}")));
    assert_contains_at_least(&deps, &expected);

    t.helper.set_query_settings(&[Setting::NoImplicitDeps]);
    let filtered_deps = t.eval_to_list_of_strings("deps(//test:my_rule)");
    assert!(
        filtered_deps.contains(&explicits.to_owned()),
        "{filtered_deps:?}"
    );
    assert!(
        !filtered_deps.contains(&implicits.to_owned()),
        "{filtered_deps:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:628 PostAnalysisQueryTest.testNoImplicitDeps_computedDefault
pub fn test_no_implicit_deps_computed_default(t: &mut AbstractQueryTest) {
    let computed_default_rule = MockRule::new(|| {
        MockRule::define(
            "computed_default_rule",
            vec![
                attribute("conspiracy", Type::String, |a| {
                    a.value(Some(AttrValue::String(
                        "space jam was a documentary".to_owned(),
                    )));
                }),
                attribute("dep", Type::Label, |a| {
                    a.allowed_file_types(FileTypeSet::AnyFile)
                        .value_computed_default(Arc::new(ComputedDefault::new_native(
                            vec!["conspiracy".to_owned()],
                            "com.google.devtools.build.lib.query2.testutil.PostAnalysisQueryTest$1",
                            Arc::new(|rule: &dyn AttributeMap| {
                                let conspiracy = rule.get("conspiracy", Type::String);
                                if conspiracy.as_ref().and_then(AttrValue::as_str)
                                    == Some("space jam was a documentary")
                                {
                                    Some(AttrValue::Label(Label::parse_canonical_unchecked(
                                        "//test:foo",
                                    )))
                                } else {
                                    None
                                }
                            }),
                        )));
                }),
            ],
        )
    });

    let builder = t.set_rule_class_providers(vec![computed_default_rule]);
    t.helper.use_rule_class_provider(builder.build());

    t.write_file(
        "test/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
cc_library(name = "foo")

computed_default_rule(name = "my_rule")
"#],
    );

    let target = "//test:my_rule";

    let deps = t.eval_to_list_of_strings(&format!("deps({target})"));
    assert!(deps.contains(&"//test:foo".to_owned()), "{deps:?}");
    t.helper.set_query_settings(&[Setting::NoImplicitDeps]);
    assert_eq!(t.eval(&format!("deps({target})")), t.eval(target));
}

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:1032 PostAnalysisQueryTest.writeSimpleTarget
fn write_simple_target(t: &mut AbstractQueryTest) {
    let simple_rule = MockRule::new(|| MockRule::define("simple_rule", vec![any_file_dep()]));
    let builder = t.set_rule_class_providers(vec![simple_rule]);
    t.helper.use_rule_class_provider(builder.build());

    t.write_file("test/BUILD", &["simple_rule(name = 'target')"]);
}

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:1043 PostAnalysisQueryTest.aliasMinus
pub fn alias_minus(t: &mut AbstractQueryTest) {
    let simple_rule = MockRule::new(|| MockRule::define("simple_rule", vec![any_file_dep()]));
    let builder = t.set_rule_class_providers(vec![simple_rule]);
    t.helper.use_rule_class_provider(builder.build());

    t.write_file(
        "p/BUILD",
        &[
            "simple_rule(name = 'dep')",
            "alias(name = 'alias', actual = 'dep')",
            "simple_rule(name = 'user', dep = ':alias')",
        ],
    );
    assert_eq!(
        t.eval_to_string("deps(//p:alias) - deps(//p:dep)"),
        "//p:alias"
    );
    // The following assertion fails if the expression `//p:alias` doesn't represent two
    // configured targets -- one configured without TestOptions (trimmed) and the other
    // configured with one (untrimmed). The untrimmed configured target is from the top-level
    // expression, whereas the trimmed one is from `//p:user`'s dependency.
    assert_eq!(
        t.eval_to_string("deps(//p:user) - deps(//p:alias)"),
        "//p:user"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:1064 PostAnalysisQueryTest.testVisibleFunctionDoesNotWork
pub fn test_visible_function_does_not_work(t: &mut AbstractQueryTest) {
    write_simple_target(t);
    let result = t.eval_throws("visible(//test:target, //test:*)", true);
    assert_eq!(
        result.message,
        "visible() is not supported on configured targets"
    );
    assert_configurable_query_code(
        &result.failure_detail,
        configurable_query::Code::VisibleFunctionNotSupported,
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:1072 PostAnalysisQueryTest.testSiblingsFunctionDoesNotWork
pub fn test_siblings_function_does_not_work(t: &mut AbstractQueryTest) {
    write_simple_target(t);
    let result = t.eval_throws("siblings(//test:target)", true);
    assert_eq!(
        result.message,
        "siblings() not supported for post analysis queries"
    );
    assert_configurable_query_code(
        &result.failure_detail,
        configurable_query::Code::SiblingsFunctionNotSupported,
    );
}

// Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryTest.java:1080 PostAnalysisQueryTest.testBuildfilesFunctionDoesNotWork
pub fn test_buildfiles_function_does_not_work(t: &mut AbstractQueryTest) {
    write_simple_target(t);
    let result = t.eval_throws("buildfiles(//test:target)", true);
    assert_eq!(
        result.message,
        "buildfiles() doesn't make sense for the configured target graph"
    );
    assert_configurable_query_code(
        &result.failure_detail,
        configurable_query::Code::BuildfilesFunctionNotSupported,
    );
}
